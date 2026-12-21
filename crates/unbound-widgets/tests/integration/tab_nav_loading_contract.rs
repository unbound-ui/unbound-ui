//! 标签页、导航视图双轨转场、方向推导、`MotionPolicy` 与加载门控跨组件回归契约测试。
//!
//! 覆盖工单 `#1423`、`#1425` 与 `#1427` 的核心不变量：
//! 1. `PageTransitionState` 三态模式（`DualSlide` / `SingleEnter` / `CrossFade`）与退场不可渲染安全降级；
//! 2. Top 左右 / Left 上下导航与水平/垂直标签页方向自适应推导；
//! 3. `MotionPolicy`（`speed_scale` 与 `reduced_motion` 0ms 瞬切）对转场、导航、标签、骨架与加载环的统一治理；
//! 4. 全部 6 种通用 `SkeletonPreset` 几何布局、边界裁剪与外围 live region 无障碍契约；
//! 5. 无骨架预设时默认回退为解析矢量 `Spinner`（`PrimType::Arc`，恒定 2 图元）；
//! 6. `LoadingGateState` 防闪烁时间窗（延迟显现、最短停留、就绪衔接与收敛静止零开销）。

use accesskit::{Live, Role};
use unbound_anim::MotionPolicy;
use unbound_gpu::data::PrimType;
use unbound_math::Rect;
use unbound_widgets::ControlState;
use unbound_widgets::frame::{
    NavigationAxis, NavigationTransitionInfo, PageTransitionState, PageTransitionTransform,
    TransitionMode, infer_horizontal_transition, infer_navigation_transition,
    infer_vertical_transition,
};
use unbound_widgets::navigation_view::{
    NAVIGATION_VIEW_SETTINGS_ID, NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem,
    NavigationViewPaneDisplayMode, NavigationViewState,
};
use unbound_widgets::skeleton::{
    DEFAULT_LOADING_DELAY_MS, DEFAULT_LOADING_MIN_VISIBLE_MS, LoadingGateConfig, LoadingGatePhase,
    LoadingGateState, LoadingPlaceholder, LoadingRevealMode, SkeletonBlockSpec, SkeletonDesc,
    SkeletonPreset, SkeletonState,
};
use unbound_widgets::spinner::{SpinnerDesc, SpinnerState, emit_spinner};
use unbound_widgets::tabs::{TabsDesc, TabsState};

#[test]
fn dual_slide_single_enter_and_cross_fade_transition_modes() {
    // 1. DualSlide：入场页从右侧滑入，退场页向左反方向微移并快速淡出。
    let mut dual = PageTransitionState::new(1).with_mode(TransitionMode::DualSlide);
    dual.navigate_with_mode(
        2,
        NavigationTransitionInfo::SlideFromRight,
        TransitionMode::DualSlide,
        true,
    );
    assert!(dual.is_animating());
    assert_eq!(dual.effective_mode(), TransitionMode::DualSlide);
    assert!(dual.tick(0.05));
    let frame = dual.current_frame();
    assert_eq!(frame.effective_mode, TransitionMode::DualSlide);
    assert_eq!(frame.incoming_route_id, 2);
    assert_eq!(frame.outgoing_route_id, Some(1));
    assert!(frame.incoming.active && frame.incoming.offset_x > 0.0);
    let Some(out_tf) = frame.outgoing else {
        panic!("DualSlide must produce outgoing transform while animating");
    };
    assert!(out_tf.active && out_tf.offset_x < 0.0);
    assert!(out_tf.opacity < 1.0);

    // 动画收敛后自动清理退场槽位并回到静止单位变换。
    assert!(!dual.tick(1.0));
    assert!(!dual.is_animating());
    let settled = dual.current_frame();
    assert_eq!(settled.outgoing_route_id, None);
    assert_eq!(settled.outgoing, None);
    assert_eq!(settled.incoming, PageTransitionTransform::identity());

    // 2. DualSlide 在退场页不可渲染时必须安全降级为 SingleEnter。
    let mut degraded = PageTransitionState::new(10).with_mode(TransitionMode::DualSlide);
    degraded.navigate_with_mode(
        20,
        NavigationTransitionInfo::SlideFromRight,
        TransitionMode::DualSlide,
        false,
    );
    assert_eq!(degraded.effective_mode(), TransitionMode::SingleEnter);
    let deg_frame = degraded.current_frame();
    assert_eq!(deg_frame.outgoing_route_id, None);
    assert_eq!(deg_frame.outgoing, None);
    assert!(deg_frame.incoming.active && deg_frame.incoming.offset_x > 0.0);

    // 3. DualSlide 动画中途退场页变为不可渲染时立即降级并移除退场层。
    let mut mid_degrade = PageTransitionState::new(30).with_mode(TransitionMode::DualSlide);
    mid_degrade.navigate_with_mode(
        31,
        NavigationTransitionInfo::SlideFromLeft,
        TransitionMode::DualSlide,
        true,
    );
    assert_eq!(mid_degrade.effective_mode(), TransitionMode::DualSlide);
    mid_degrade.set_outgoing_renderable(false);
    assert_eq!(mid_degrade.effective_mode(), TransitionMode::SingleEnter);
    assert_eq!(mid_degrade.current_frame().outgoing_route_id, None);

    // 4. 默认 SingleEnter：无需显式指定模式，仅构建入场页、无退场槽位且垂直位移收紧为 20dp。
    assert_eq!(TransitionMode::default(), TransitionMode::SingleEnter);
    let mut single = PageTransitionState::new(40);
    assert_eq!(single.mode(), TransitionMode::SingleEnter);
    single.navigate(41, NavigationTransitionInfo::SlideFromBottom);
    assert_eq!(single.effective_mode(), TransitionMode::SingleEnter);
    let single_frame = single.current_frame();
    assert_eq!(single_frame.effective_mode, TransitionMode::SingleEnter);
    assert_eq!(single_frame.outgoing_route_id, None);
    assert_eq!(single_frame.outgoing, None);
    assert!((single_frame.incoming.offset_y - 20.0).abs() < 1e-4);

    // 5. CrossFade：原地淡入淡出，无空间位移。
    let mut fade = PageTransitionState::new(50).with_mode(TransitionMode::CrossFade);
    fade.navigate_with_mode(
        51,
        NavigationTransitionInfo::SlideFromRight,
        TransitionMode::CrossFade,
        true,
    );
    assert!(fade.tick(0.06));
    let fade_frame = fade.current_frame();
    assert_eq!(fade_frame.effective_mode, TransitionMode::CrossFade);
    assert!(fade_frame.incoming.offset_x.abs() < f32::EPSILON);
    assert!(fade_frame.incoming.offset_y.abs() < f32::EPSILON);
    let Some(fade_out) = fade_frame.outgoing else {
        panic!("CrossFade must keep outgoing layer while fading out");
    };
    assert!(fade_out.offset_x.abs() < f32::EPSILON);
    assert!(fade_out.offset_y.abs() < f32::EPSILON);
    assert!(fade_out.opacity < 1.0);
}

#[test]
fn top_horizontal_and_left_vertical_direction_inference() {
    // 基础轴向方向推导。
    assert_eq!(
        infer_horizontal_transition(None, 0),
        NavigationTransitionInfo::Entrance
    );
    assert_eq!(
        infer_horizontal_transition(Some(1), 1),
        NavigationTransitionInfo::Suppress
    );
    assert_eq!(
        infer_horizontal_transition(Some(0), 2),
        NavigationTransitionInfo::SlideFromRight
    );
    assert_eq!(
        infer_horizontal_transition(Some(2), 0),
        NavigationTransitionInfo::SlideFromLeft
    );
    assert_eq!(
        infer_vertical_transition(Some(0), 3),
        NavigationTransitionInfo::SlideFromBottom
    );
    assert_eq!(
        infer_vertical_transition(Some(3), 0),
        NavigationTransitionInfo::SlideFromTop
    );
    assert_eq!(
        infer_navigation_transition(NavigationAxis::Hierarchical, Some(0), 1),
        NavigationTransitionInfo::Entrance
    );

    // 水平 TabsDesc 按索引与稳定 ID 推导左右方向。
    let tabs = TabsDesc::new(
        Rect::new(0.0, 0.0, 480.0, 36.0),
        &["Overview", "Console", "Settings"],
    );
    assert_eq!(
        tabs.infer_transition(Some(0), 2),
        NavigationTransitionInfo::SlideFromRight
    );
    assert_eq!(
        tabs.infer_transition(Some(2), 1),
        NavigationTransitionInfo::SlideFromLeft
    );
    let id0 = tabs.items[0].id;
    let id2 = tabs.items[2].id;
    assert_eq!(
        tabs.infer_transition_by_id(Some(id0), id2),
        NavigationTransitionInfo::SlideFromRight
    );
    assert_eq!(
        tabs.infer_transition_by_id(Some(id2), id0),
        NavigationTransitionInfo::SlideFromLeft
    );
    assert_eq!(
        tabs.infer_transition_by_id(Some(id0), id0),
        NavigationTransitionInfo::Suppress
    );

    // NavigationView：Top 模式左右推导，Left 模式上下推导，跨层级与 Settings 页脚微升。
    let items = vec![
        NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home")),
        NavigationViewMenuItem::item(NavigationViewItem::new(2, "Library").with_children(vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(21, "Pinned")),
        ])),
        NavigationViewMenuItem::item(NavigationViewItem::new(3, "Analytics")),
    ];
    let top_nav = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1200.0, 720.0), items.clone())
        .pane_display_mode(NavigationViewPaneDisplayMode::Top);
    assert_eq!(
        top_nav.infer_transition(Some(1), 3),
        NavigationTransitionInfo::SlideFromRight
    );
    assert_eq!(
        top_nav.infer_transition(Some(3), 1),
        NavigationTransitionInfo::SlideFromLeft
    );

    let left_nav = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1200.0, 720.0), items)
        .pane_display_mode(NavigationViewPaneDisplayMode::Left);
    assert_eq!(
        left_nav.infer_transition(Some(1), 3),
        NavigationTransitionInfo::SlideFromBottom
    );
    assert_eq!(
        left_nav.infer_transition(Some(3), 1),
        NavigationTransitionInfo::SlideFromTop
    );
    assert_eq!(
        left_nav.infer_transition(Some(1), 21),
        NavigationTransitionInfo::Entrance
    );
    assert_eq!(
        left_nav.infer_transition(Some(1), NAVIGATION_VIEW_SETTINGS_ID),
        NavigationTransitionInfo::Entrance
    );
}

#[test]
fn motion_policy_speed_scale_and_reduced_motion_alignment() {
    // 1. PageTransitionState：2x 加速前进更快，reduced_motion 0ms 瞬切。
    let mut normal_pt = PageTransitionState::new(1);
    let mut fast_pt = PageTransitionState::new(1).with_policy(MotionPolicy::new(false, 2.0));
    normal_pt.navigate(2, NavigationTransitionInfo::SlideFromRight);
    fast_pt.navigate(2, NavigationTransitionInfo::SlideFromRight);
    let _ = normal_pt.tick(0.06);
    let _ = fast_pt.tick(0.06);
    assert!(
        fast_pt.progress() > normal_pt.progress(),
        "2x speed_scale must advance page transition further"
    );

    let mut reduced_pt = PageTransitionState::new(1).with_policy(MotionPolicy::reduced());
    reduced_pt.navigate(2, NavigationTransitionInfo::SlideFromRight);
    assert!(!reduced_pt.is_animating());
    assert_eq!(reduced_pt.progress(), 1.0);
    assert_eq!(reduced_pt.current_frame().outgoing_route_id, None);

    // 2. TabsState：2x 加速推进弹簧，reduced_motion 立即吸附。
    let tabs_desc = TabsDesc::new(Rect::new(0.0, 0.0, 480.0, 36.0), &["A", "B", "C"]);
    let mut normal_tabs = TabsState::new(0);
    normal_tabs.snap(&tabs_desc);
    let mut fast_tabs = normal_tabs.clone();
    normal_tabs.active = 2;
    fast_tabs.active = 2;
    normal_tabs.sync(&tabs_desc);
    fast_tabs.sync(&tabs_desc);
    let _ = normal_tabs.advance_with_policy(0.016, MotionPolicy::normal());
    let _ = fast_tabs.advance_with_policy(0.016, MotionPolicy::new(false, 2.0));
    assert!(fast_tabs.indicator_x.value > normal_tabs.indicator_x.value);

    let mut reduced_tabs = TabsState::new(0);
    reduced_tabs.snap(&tabs_desc);
    reduced_tabs.set_motion_policy(MotionPolicy::reduced());
    reduced_tabs.active = 2;
    reduced_tabs.sync(&tabs_desc);
    assert!(!reduced_tabs.is_animating());

    // 3. NavigationViewState：reduced_motion 单步瞬切至紧凑宽度并静止。
    let nav_desc = NavigationViewDesc::new(
        Rect::new(0.0, 0.0, 1280.0, 720.0),
        vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home")),
            NavigationViewMenuItem::item(NavigationViewItem::new(2, "Tools")),
        ],
    )
    .pane_display_mode(NavigationViewPaneDisplayMode::Left);
    let mut nav_state = NavigationViewState::from_desc(&nav_desc);
    nav_state.set_pane_open(false, &nav_desc);
    assert!(nav_state.is_animating());
    assert!(!nav_state.tick_with_policy(0.001, &nav_desc, MotionPolicy::reduced()));
    assert!(!nav_state.is_animating());
    assert_eq!(
        nav_state.pane_width_spring.value,
        nav_desc.compact_pane_length
    );

    // 4. SkeletonState 与 SpinnerState：reduced_motion 停止请求连续帧且骨架降级为静态块。
    let mut sk = SkeletonState::new();
    assert!(sk.tick_with_policy(0.05, true, MotionPolicy::normal()));
    assert!(!sk.tick_with_policy(0.05, true, MotionPolicy::reduced()));
    let sk_desc = SkeletonDesc::new(Rect::new(0.0, 0.0, 120.0, 16.0)).animated();
    let normal_sk = sk_desc.render_with_policy(&sk, MotionPolicy::normal());
    assert_eq!(normal_sk.primitives.len(), 1);
    assert_eq!(normal_sk.payloads.len(), 1);
    assert!(normal_sk.payloads[0].is_mirrored_gradient());

    let reduced_sk = sk_desc.render_with_policy(&sk, MotionPolicy::reduced());
    assert_eq!(reduced_sk.primitives.len(), 1);
    assert!(reduced_sk.payloads.is_empty());

    let mut sp = SpinnerState::new();
    assert!(sp.tick_with_policy(0.05, true, MotionPolicy::normal()));
    assert!(!sp.tick_with_policy(0.05, true, MotionPolicy::reduced()));
}

#[test]
fn six_skeleton_presets_and_analytic_spinner_fallback_contract() {
    let bounds = Rect::new(24.0, 32.0, 640.0, 320.0);
    let presets = [
        SkeletonPreset::list(4),
        SkeletonPreset::card_grid(3, 6),
        SkeletonPreset::tile_grid(3, 6),
        SkeletonPreset::settings_cards(3),
        SkeletonPreset::detail_split(),
        SkeletonPreset::text_block(5),
        SkeletonPreset::custom(vec![
            SkeletonBlockSpec::new(Rect::new(0.0, 0.0, 180.0, 24.0)).with_radius(8.0),
            SkeletonBlockSpec::new(Rect::new(0.0, 36.0, 400.0, 16.0)),
        ]),
    ];

    let sk_state = SkeletonState::new();
    let sp_state = SpinnerState::new();

    for preset in &presets {
        let blocks = preset.layout(bounds, true, 400);
        assert!(
            !blocks.is_empty(),
            "preset {preset:?} must emit at least one skeleton block"
        );
        for block in &blocks {
            assert!(block.rect.origin.x >= bounds.origin.x - 1e-3);
            assert!(block.rect.origin.y >= bounds.origin.y - 1e-3);
            assert!(block.rect.max().x <= bounds.max().x + 1e-3);
            assert!(block.rect.max().y <= bounds.max().y + 1e-3);
            // 单个装饰骨架块不得暴露独立无障碍节点。
            let single_out = block.render_with_policy(&sk_state, MotionPolicy::normal());
            assert!(single_out.a11y.is_none());
        }

        // 外围 LoadingPlaceholder 必须暴露单一 Role::Status + Live::Polite + busy 语义节点。
        let out = LoadingPlaceholder::new(bounds)
            .with_preset(preset.clone())
            .with_label("Loading items")
            .render(&sk_state, &sp_state, true, MotionPolicy::normal());
        assert!(!out.primitives.is_empty());
        let Some(a11y) = out.a11y else {
            panic!("LoadingPlaceholder must emit outer status live region");
        };
        assert_eq!(a11y.role, Role::Status);
        assert_eq!(a11y.live, Some(Live::Polite));
        assert_eq!(a11y.value, "busy");
    }

    // SettingsCards 预设默认遵守 69px 卡高 + 3px 间距几何契约。
    let settings_preset = SkeletonPreset::settings_cards(3);
    assert_eq!(
        settings_preset,
        SkeletonPreset::SettingsCards {
            count: 3,
            card_height: 69.0,
            gap: 3.0,
        }
    );

    // 无骨架预设时默认回退为解析矢量 Spinner（恒定 2 个 PrimType::Arc 圆弧图元）。
    let fallback_out = LoadingPlaceholder::new(bounds)
        .with_label("Fetching data")
        .render(&sk_state, &sp_state, true, MotionPolicy::normal());
    assert_eq!(fallback_out.primitives.len(), 2);
    for prim in &fallback_out.primitives {
        assert_eq!(prim.prim_type(), PrimType::Arc);
    }

    // 直接调用 emit_spinner 同样恒定输出 2 个 PrimType::Arc 图元。
    let direct_spinner = emit_spinner(
        &SpinnerDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0), 0.25),
        ControlState::default(),
    );
    assert_eq!(direct_spinner.primitives.len(), 2);
    for prim in &direct_spinner.primitives {
        assert_eq!(prim.prim_type(), PrimType::Arc);
    }
}

#[test]
fn loading_gate_anti_flicker_window_and_reduced_motion_contract() {
    let default_cfg = LoadingGateConfig::default();
    assert_eq!(default_cfg.delay_ms, DEFAULT_LOADING_DELAY_MS);
    assert_eq!(default_cfg.min_visible_ms, DEFAULT_LOADING_MIN_VISIBLE_MS);

    // 1. 快速加载（< 250ms 延迟窗内完成）：永不显现占位符，直接回到 Ready 防止瞬闪。
    let mut fast_gate = LoadingGateState::loading(default_cfg);
    assert_eq!(fast_gate.phase(), LoadingGatePhase::PendingDelay);
    assert!(!fast_gate.show_placeholder());
    assert!(!fast_gate.content_ready());
    assert!(fast_gate.is_busy());
    assert!(fast_gate.tick(0.12, MotionPolicy::normal()));
    assert_eq!(fast_gate.phase(), LoadingGatePhase::PendingDelay);
    fast_gate.set_loading_with_policy(false, MotionPolicy::normal());
    assert_eq!(fast_gate.phase(), LoadingGatePhase::Ready);
    assert!(!fast_gate.show_placeholder());
    assert!(fast_gate.content_ready());
    assert!(!fast_gate.is_animating(MotionPolicy::normal()));

    // 2. 慢速加载：跨越 250ms 后显现，提前就绪受 200ms 最短停留保护，满后平滑 Revealing -> Ready。
    let mut slow_gate = LoadingGateState::loading(
        LoadingGateConfig::default().with_reveal_mode(LoadingRevealMode::Entrance),
    );
    assert!(slow_gate.tick(0.26, MotionPolicy::normal()));
    assert_eq!(slow_gate.phase(), LoadingGatePhase::Visible);
    assert!(slow_gate.show_placeholder());
    assert!(!slow_gate.content_ready());

    // 仅显现 10ms 时数据就绪，必须继续保持 Visible 直到满足 200ms 最短停留。
    slow_gate.set_loading_with_policy(false, MotionPolicy::normal());
    assert_eq!(slow_gate.phase(), LoadingGatePhase::Visible);
    assert!(slow_gate.tick(0.10, MotionPolicy::normal()));
    assert_eq!(slow_gate.phase(), LoadingGatePhase::Visible);

    // 满 200ms 后进入 Revealing：content_ready 立即置 true，Entrance 产生正向 Y 微升位移。
    assert!(slow_gate.tick(0.12, MotionPolicy::normal()));
    assert_eq!(slow_gate.phase(), LoadingGatePhase::Revealing);
    assert!(slow_gate.content_ready());
    assert!(slow_gate.content_offset_y(MotionPolicy::normal()) > 0.0);
    assert!(slow_gate.placeholder_opacity() < 1.0);

    // 推进至收敛后进入 Ready，停止请求连续帧（0% CPU/GPU）。
    assert!(!slow_gate.tick(1.0, MotionPolicy::normal()));
    assert_eq!(slow_gate.phase(), LoadingGatePhase::Ready);
    assert!(!slow_gate.show_placeholder());
    assert!(slow_gate.content_ready());
    assert!(!slow_gate.is_animating(MotionPolicy::normal()));
    assert!(!slow_gate.tick(0.016, MotionPolicy::normal()));

    // 3. 减弱动效模式下跳过 Revealing 过渡，直接瞬切至 Ready。
    let mut reduced_gate = LoadingGateState::loading(LoadingGateConfig::immediate());
    assert_eq!(reduced_gate.phase(), LoadingGatePhase::Visible);
    let _ = reduced_gate.tick(0.25, MotionPolicy::reduced());
    reduced_gate.set_loading_with_policy(false, MotionPolicy::reduced());
    assert_eq!(reduced_gate.phase(), LoadingGatePhase::Ready);
    assert!(!reduced_gate.is_animating(MotionPolicy::reduced()));
    assert_eq!(reduced_gate.content_offset_y(MotionPolicy::reduced()), 0.0);
}

#[test]
fn twelve_collection_and_header_descs_derive_skeleton_contract() {
    use unbound_widgets::ergonomics::UiWidget;
    use unbound_widgets::skeleton::{
        ColumnSkeletonHint, SkeletonContract, SkeletonDerivable, SkeletonViewport,
    };
    use unbound_widgets::{
        ColumnHeaderBarDesc, ColumnHeaderSpec, ColumnSpec, DagTableDesc, DataColumnSpec,
        DataGridDesc, ExcelColumnFilterTableDesc, ExcelFilterColumn, GenericDataTableDesc,
        ListBoxDesc, PropertyGridDesc, ScrollPersistence, TableDesc, TreeTableDesc, TreeViewDesc,
        VirtualGridDesc, VirtualMasonryDesc,
    };

    fn assert_blocks_clipped(blocks: &[SkeletonDesc], bounds: Rect, label: &str) {
        for block in blocks {
            assert!(
                block.rect.origin.x >= bounds.origin.x - 1e-3
                    && block.rect.origin.y >= bounds.origin.y - 1e-3
                    && block.rect.max().x <= bounds.max().x + 1e-3
                    && block.rect.max().y <= bounds.max().y + 1e-3,
                "{label}: skeleton block {:?} escaped bounds {:?}",
                block.rect,
                bounds
            );
        }
    }

    // 显式声明 SKELETON_CONTRACT = Structured 的 UiWidget 集合容器。
    assert_eq!(ListBoxDesc::SKELETON_CONTRACT, SkeletonContract::Structured);
    assert_eq!(
        VirtualGridDesc::SKELETON_CONTRACT,
        SkeletonContract::Structured
    );
    assert_eq!(
        ExcelColumnFilterTableDesc::SKELETON_CONTRACT,
        SkeletonContract::Structured
    );

    let normal_bounds = Rect::new(16.0, 24.0, 640.0, 320.0);
    let narrow_bounds = Rect::new(0.0, 0.0, 48.0, 120.0);
    let zero_bounds = Rect::new(0.0, 0.0, 0.0, 0.0);

    let normal_vp = SkeletonViewport::new(normal_bounds.width(), normal_bounds.height());
    let narrow_vp = SkeletonViewport::new(narrow_bounds.width(), narrow_bounds.height());
    let zero_vp = SkeletonViewport::new(0.0, 0.0);

    let header = ColumnHeaderBarDesc::new(
        Rect::new(0.0, 0.0, 640.0, 32.0),
        vec![
            ColumnHeaderSpec::new("Name", 220.0),
            ColumnHeaderSpec::new("Type", 140.0),
            ColumnHeaderSpec::new("Size", 100.0).right_aligned(),
        ],
    );
    // ColumnHeaderBarDesc 默认 show_header = false，供下游保留真实列头复用。
    match header.derive_skeleton(normal_vp) {
        SkeletonPreset::Table {
            columns,
            show_header,
            ..
        } => {
            assert!(!show_header);
            assert_eq!(columns.len(), 3);
            assert_eq!(columns[0].hint, ColumnSkeletonHint::IconAndLabel);
            assert_eq!(columns[2].hint, ColumnSkeletonHint::TextRight);
        }
        other => panic!("expected Table preset for ColumnHeaderBarDesc, got {other:?}"),
    }
    match header.derive_skeleton(
        normal_vp
            .with_show_header(true)
            .with_row_height_override(44.0),
    ) {
        SkeletonPreset::Table {
            show_header,
            row_height,
            ..
        } => {
            assert!(show_header);
            assert!((row_height - 44.0).abs() < 1e-3);
        }
        other => panic!("expected Table preset with overrides, got {other:?}"),
    }

    let table = TableDesc::new(
        normal_bounds,
        vec![
            ColumnSpec::new("Name", 220.0),
            ColumnSpec::new("Count", 120.0).right_aligned(),
        ],
    );
    let data_grid = DataGridDesc::new(normal_bounds, (0, 0), false);
    let tree_view = TreeViewDesc::new(normal_bounds);
    let list_box = ListBoxDesc::new(normal_bounds, ["Alpha", "Beta"]);
    match list_box.derive_skeleton(normal_vp.with_row_height_override(36.0)) {
        SkeletonPreset::List {
            show_leading,
            row_height,
            ..
        } => {
            assert!(!show_leading);
            assert!((row_height - 36.0).abs() < 1e-3);
        }
        other => panic!("expected List preset for ListBoxDesc, got {other:?}"),
    }

    let virtual_grid = VirtualGridDesc::new(normal_bounds, 10_000);
    let virtual_masonry = VirtualMasonryDesc::new(normal_bounds, 4);
    match virtual_masonry.derive_skeleton(narrow_vp) {
        SkeletonPreset::CardGrid { columns, .. } => {
            assert_eq!(columns, 1);
        }
        other => panic!("expected CardGrid preset for VirtualMasonryDesc, got {other:?}"),
    }

    let dag_table = DagTableDesc::new(
        normal_bounds,
        vec![
            ColumnSpec::new("Commit", 240.0),
            ColumnSpec::new("Author", 120.0),
        ],
        ScrollPersistence::Ephemeral,
    );
    let property_grid = PropertyGridDesc::new(normal_bounds, Vec::new());
    let tree_table = TreeTableDesc::new(
        normal_bounds,
        vec![
            ColumnSpec::new("Node", 200.0),
            ColumnSpec::new("Value", 120.0).right_aligned(),
        ],
    );
    let generic_data_table = GenericDataTableDesc::new(
        normal_bounds,
        vec![
            DataColumnSpec::new("name", "Name", 180.0),
            DataColumnSpec::new("status", "Status", 120.0),
        ],
        10,
    );
    let excel_table = ExcelColumnFilterTableDesc::new(normal_bounds).with_columns(vec![
        ExcelFilterColumn::new("Name"),
        ExcelFilterColumn::new("Status"),
    ]);

    let items: [(&str, &dyn SkeletonDerivable); 12] = [
        ("ColumnHeaderBarDesc", &header),
        ("TableDesc", &table),
        ("DataGridDesc", &data_grid),
        ("TreeViewDesc", &tree_view),
        ("ListBoxDesc", &list_box),
        ("VirtualGridDesc", &virtual_grid),
        ("VirtualMasonryDesc", &virtual_masonry),
        ("DagTableDesc", &dag_table),
        ("PropertyGridDesc", &property_grid),
        ("TreeTableDesc", &tree_table),
        ("GenericDataTableDesc", &generic_data_table),
        ("ExcelColumnFilterTableDesc", &excel_table),
    ];

    for (name, desc) in items {
        let normal_preset = desc.derive_skeleton(normal_vp);
        let normal_blocks = normal_preset.layout(normal_bounds, true, 400);
        assert!(
            !normal_blocks.is_empty(),
            "{name} must emit at least one skeleton block in normal viewport"
        );
        // O(Viewport) 图元数量上限保护。
        assert!(
            normal_blocks.len() <= 256,
            "{name} emitted too many skeleton blocks: {}",
            normal_blocks.len()
        );
        assert_blocks_clipped(&normal_blocks, normal_bounds, name);

        let narrow_blocks = desc
            .derive_skeleton(narrow_vp)
            .layout(narrow_bounds, false, 400);
        assert_blocks_clipped(&narrow_blocks, narrow_bounds, name);

        let zero_blocks = desc
            .derive_skeleton(zero_vp)
            .layout(zero_bounds, false, 400);
        assert!(
            zero_blocks.is_empty(),
            "{name} must emit no skeleton blocks in zero viewport"
        );
    }
}
