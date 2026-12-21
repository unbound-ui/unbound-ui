//! Portal 层 `CustomViewport` 深度保底、内建 HUD 带内抬升与跨 `ZBand` 边界回归护栏测试。
//!
//! 覆盖：
//! 1. `WindowOverlay`（`z_base = 1020`）下 `custom_viewport_with_overlay` 的内建 HUD
//!    （`BoxSurface`/`InteractiveHit` 面板、`Button`、`Text`、`CustomLayoutWidget`、`RawOutput` 及图标/子命中）
//!    渲染原语、图标与命中 `z_index` 严格高于 `CustomViewport` 表面且 `<= LayerTier::GlobalIsland.max()`；
//! 2. `Flow`（模拟 Quick Peek 幽灵窗带 `.fill_color(...)` 外框）与 `WindowOverlay`
//!    （模拟 Space 全屏 `主舞台` 带 `NodeFlags::INTERACTIVE` + `.fill_token(...)`）下，
//!    低 `desc.z`（如 `10`/`0`）的 `CustomViewport` 在浅层及 70 层深度饱和边界均零反杀，
//!    `HitRouter::pick` 恒定命中子 `CustomViewport`；
//! 3. 跨 `ZBand` 边界不变量与同带高净空外围 Chrome（`z_base + 600`）严格偏序：
//!    `主舞台 < CustomViewport < 内建 HUD < 同带高净空 Chrome < Popup (10_000) < Modal (50_000)`；
//! 4. 贴顶封顶（`z_base = 9_995`）绝不跨带越界、overlay 内嵌套高带 `Popup` 不被误降级，
//!    以及 `Popup` / `Modal` / `TopMost` 多 `ZBand` 下的带内抬升等价类。

use unbound_abi::{Edges, FillColor, LayerTier, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutDesc,
    ModalSizePreset, StandardModal, ViewBuilder, WINDOW_CONTENT_OVERLAY_Z_BASE,
    WindowContentOverlayDesc,
};
use unbound_gpu::ViewportId;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitLayer, HitRegion, PointerButton, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::overlay::OverlayKind;
use unbound_widgets::primitive::surface;
use unbound_widgets::{
    ButtonDesc, CONTROL_LAYER, CustomViewportDesc, IconDrawCommand, WidgetOutput,
};

/// 读取指定节点键在当前帧场景中的全部图元最小/最大绘制深度与图元数量。
fn node_prim_z_range<A: Application>(rt: &AppRuntime<A>, key: u64) -> (u16, u16, usize) {
    let span = rt
        .scene()
        .node_spans
        .get(&key)
        .copied()
        .unwrap_or_else(|| panic!("missing primitive span for node {key:#x}"));
    let prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
    assert!(
        !prims.is_empty(),
        "node {key:#x} must emit at least one primitive"
    );
    let min_z = prims
        .iter()
        .map(|p| p.depth_u16())
        .min()
        .expect("non-empty");
    let max_z = prims
        .iter()
        .map(|p| p.depth_u16())
        .max()
        .expect("non-empty");
    (min_z, max_z, prims.len())
}

/// 在命中路由器中查找指定节点键的 `(layer, z, bounds)` 快照（避免持有对 `AppRuntime` 的借用）。
fn hit_info<A: Application>(rt: &AppRuntime<A>, key: u64) -> (HitLayer, u32, Rect) {
    let region = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == key)
        .unwrap_or_else(|| panic!("missing HitRegion for node {key:#x}"));
    (region.layer, region.z, region.bounds)
}

// =============================================================================
// 1. WindowOverlay (z_base = 1020) 下 custom_viewport_with_overlay 内建 HUD 全路径抬升
// =============================================================================

#[test]
fn window_overlay_custom_viewport_overlay_lifts_hud_primitives_icons_and_hits_within_band() {
    const OVERLAY_ROOT: u64 = 0x2588_0100;
    const VIEWPORT_KEY: u64 = 0x2588_0101;
    const HUD_PANEL_KEY: u64 = 0x2588_0102;
    const HUD_BTN_KEY: u64 = 0x2588_0103;
    const HUD_TEXT_KEY: u64 = 0x2588_0104;
    const HUD_CUSTOM_KEY: u64 = 0x2588_0105;
    const HUD_CUSTOM_SUB_HIT_KEY: u64 = 0x2588_0106;
    const HUD_RAW_KEY: u64 = 0x2588_0107;
    const HUD_RAW_SUB_HIT_KEY: u64 = 0x2588_0108;

    #[derive(Default)]
    struct HudState {
        hud_btn_clicks: usize,
        hud_custom_downs: usize,
        hud_custom_sub_downs: usize,
        hud_raw_downs: usize,
        viewport_downs: usize,
    }

    struct WindowOverlayHudApp;

    impl Application for WindowOverlayHudApp {
        type State = HudState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            HudState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } if node == HUD_BTN_KEY => {
                    state.hud_btn_clicks += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::PointerDown { target, .. } if target == Some(HUD_CUSTOM_KEY) => {
                    state.hud_custom_downs += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::PointerDown { target, .. } if target == Some(HUD_CUSTOM_SUB_HIT_KEY) => {
                    state.hud_custom_sub_downs += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::PointerDown { target, .. } if target == Some(HUD_RAW_KEY) => {
                    state.hud_raw_downs += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::PointerDown { target, .. } if target == Some(VIEWPORT_KEY) => {
                    state.viewport_downs += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let desc = WindowContentOverlayDesc::new(OVERLAY_ROOT)
                .full_window()
                .opaque_occludes_background(true);
            assert_eq!(desc.z_index, WINDOW_CONTENT_OVERLAY_Z_BASE);

            ui.window_content_overlay(desc, |ov, _bounds| {
                let vp_desc = CustomViewportDesc::new(ViewportId::new(901))
                    .with_size(Vec2::new(600.0, 400.0))
                    .with_interactive(true)
                    .with_z(10)
                    .with_alt("WindowOverlay 3D Stage");

                ov.custom_viewport_with_overlay(
                    VIEWPORT_KEY,
                    RawNodeDesc::container()
                        .column()
                        .gap(8.0)
                        .padding(Edges::all(12.0))
                        .size(600.0, 400.0),
                    vp_desc,
                    |hud| {
                        // 1. BoxSurface + Button + Text 组合 HUD 面板
                        hud.container(
                            HUD_PANEL_KEY,
                            RawNodeDesc::container()
                                .row()
                                .gap(8.0)
                                .padding(Edges::all(6.0))
                                .fill_token(u32::from(Token::SURFACE_RAISED.raw()))
                                .flags(NodeFlags::INTERACTIVE),
                            |panel| {
                                panel.button(
                                    HUD_BTN_KEY,
                                    ButtonDesc::new(
                                        Rect::new(0.0, 0.0, 120.0, 32.0),
                                        "Reset Camera",
                                    ),
                                );
                                panel.text_primary(HUD_TEXT_KEY, "FPS 120", 13.0, 600);
                            },
                        );

                        // 2. CustomLayoutWidget（故意以极低 z = 1 发射图元、图标、主命中与子命中，
                        //    验证 emit_custom_layout_widget 在 WindowOverlay 下完整带内抬升）
                        hud.custom_layout_widget(
                            HUD_CUSTOM_KEY,
                            RawNodeDesc::container().size(160.0, 40.0),
                            |emit_ctx, _text_ctx| {
                                let main_rect = emit_ctx.rect;
                                let sub_rect = Rect::new(
                                    main_rect.origin.x + 120.0,
                                    main_rect.origin.y + 4.0,
                                    32.0,
                                    32.0,
                                );
                                let icon_rect = Rect::new(
                                    main_rect.origin.x + 8.0,
                                    main_rect.origin.y + 12.0,
                                    16.0,
                                    16.0,
                                );
                                WidgetOutput {
                                    primitives: vec![surface(
                                        main_rect,
                                        6.0,
                                        Token::SURFACE_RAISED,
                                        1,
                                    )],
                                    icons: vec![IconDrawCommand::centered(
                                        IconSource::fluent(FluentIcon::ChevronDown),
                                        icon_rect,
                                        16.0,
                                        IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(1),
                                    )],
                                    hit: Some(
                                        HitRegion::new(emit_ctx.key, CONTROL_LAYER, 1, main_rect)
                                            .with_shape(Shape::Rect)
                                            .with_cursor(CursorKind::Pointer),
                                    ),
                                    sub_hits: vec![
                                        HitRegion::new(
                                            HUD_CUSTOM_SUB_HIT_KEY,
                                            CONTROL_LAYER,
                                            2,
                                            sub_rect,
                                        )
                                        .with_shape(Shape::Rect)
                                        .with_cursor(CursorKind::Pointer),
                                    ]
                                    .into(),
                                    ..Default::default()
                                }
                            },
                        );

                        // 3. RawOutput（故意以极低 z = 1 发射图元、图标、主命中与子命中，
                        //    验证 lift_custom_viewport_overlay_z 在 Portal 层直接按 control_floor 抬升）
                        let raw_rect = Rect::new(24.0, 140.0, 120.0, 36.0);
                        let raw_sub_rect = Rect::new(112.0, 144.0, 28.0, 28.0);
                        hud.push(
                            HUD_RAW_KEY,
                            WidgetOutput {
                                primitives: vec![surface(raw_rect, 4.0, Token::ACCENT, 1)],
                                icons: vec![IconDrawCommand::centered(
                                    IconSource::fluent(FluentIcon::Menu),
                                    Rect::new(30.0, 150.0, 16.0, 16.0),
                                    16.0,
                                    IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(1),
                                )],
                                hit: Some(HitRegion::new(
                                    HUD_RAW_KEY,
                                    HitLayer::PageChrome,
                                    1,
                                    raw_rect,
                                )),
                                sub_hits: vec![HitRegion::new(
                                    HUD_RAW_SUB_HIT_KEY,
                                    HitLayer::PageChrome,
                                    2,
                                    raw_sub_rect,
                                )]
                                .into(),
                                ..Default::default()
                            },
                        );
                    },
                );
            });
        }
    }

    let mut rt = AppRuntime::new(WindowOverlayHudApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);

    let band_max = LayerTier::GlobalIsland.max();
    let (vp_min_z, vp_max_z, _) = node_prim_z_range(&rt, VIEWPORT_KEY);
    let (_, vp_hit_z, _) = hit_info(&rt, VIEWPORT_KEY);
    assert!(
        vp_min_z >= WINDOW_CONTENT_OVERLAY_Z_BASE && vp_max_z <= band_max,
        "viewport primitives ({vp_min_z}..={vp_max_z}) must reside in LayerTier::GlobalIsland"
    );

    // 所有内建 HUD 子组件（含 CustomLayoutWidget 与 RawOutput 光栅化后的图标图元）均严格高于视口表面，
    // 且严格封顶于 LayerTier::GlobalIsland.max()（绝不跨带越界进入 Popup 10_000）。
    for key in [HUD_BTN_KEY, HUD_TEXT_KEY, HUD_CUSTOM_KEY, HUD_RAW_KEY] {
        let (min_z, max_z, prim_count) = node_prim_z_range(&rt, key);
        if key == HUD_CUSTOM_KEY || key == HUD_RAW_KEY {
            assert!(
                prim_count >= 2,
                "HUD node {key:#x} must include both surface and rasterized icon primitives, got {prim_count}"
            );
        }
        assert!(
            min_z > vp_max_z && max_z <= band_max,
            "HUD node {key:#x} primitives ({min_z}..={max_z}) must be strictly above viewport ({vp_max_z}) and <= WindowOverlay.max() ({band_max})"
        );
    }

    // 所有交互式 HUD（含 BoxSurface 面板、Button、CustomLayoutWidget、RawOutput 及子命中）
    // 的命中 Z 均严格高于视口命中 Z 且不跨带。
    for key in [
        HUD_PANEL_KEY,
        HUD_BTN_KEY,
        HUD_CUSTOM_KEY,
        HUD_CUSTOM_SUB_HIT_KEY,
        HUD_RAW_KEY,
        HUD_RAW_SUB_HIT_KEY,
    ] {
        let (layer, z, _) = hit_info(&rt, key);
        assert!(
            z > vp_hit_z && z <= u32::from(band_max),
            "HUD hit {key:#x} z={z} must be strictly above viewport hit z={vp_hit_z} and <= {band_max}"
        );
        assert_eq!(
            layer,
            HitLayer::PageChrome,
            "WindowOverlay HUD hit {key:#x} must project to HitLayer::PageChrome"
        );
    }

    assert!(
        rt.last_frame_layer_tier_overflows().is_empty(),
        "WindowOverlay HUD lifting must not trigger LayerTier overflow diagnostics: {:?}",
        rt.last_frame_layer_tier_overflows()
    );

    // 验证 HitRouter::pick 与真实点击事件路由到对应 HUD 与视口空白区域。
    let (_, _, btn_bounds) = hit_info(&rt, HUD_BTN_KEY);
    let (_, _, custom_bounds) = hit_info(&rt, HUD_CUSTOM_KEY);
    let (_, _, custom_sub_bounds) = hit_info(&rt, HUD_CUSTOM_SUB_HIT_KEY);
    let (_, _, raw_bounds) = hit_info(&rt, HUD_RAW_KEY);

    let btn_center = btn_bounds.center();
    let custom_left = Vec2::new(custom_bounds.origin.x + 24.0, custom_bounds.center().y);
    let custom_sub_center = custom_sub_bounds.center();
    let raw_left = Vec2::new(raw_bounds.origin.x + 24.0, raw_bounds.center().y);
    let vp_blank = Vec2::new(450.0, 320.0);

    assert_eq!(
        rt.router().pick(btn_center).map(|r| r.node),
        Some(HUD_BTN_KEY)
    );
    assert_eq!(
        rt.router().pick(custom_left).map(|r| r.node),
        Some(HUD_CUSTOM_KEY)
    );
    assert_eq!(
        rt.router().pick(custom_sub_center).map(|r| r.node),
        Some(HUD_CUSTOM_SUB_HIT_KEY)
    );
    assert_eq!(
        rt.router().pick(raw_left).map(|r| r.node),
        Some(HUD_RAW_KEY)
    );
    assert_eq!(
        rt.router().pick(vp_blank).map(|r| r.node),
        Some(VIEWPORT_KEY)
    );

    rt.pointer_move(btn_center);
    rt.pointer_down(btn_center, PointerButton::Left);
    rt.pointer_up(btn_center, PointerButton::Left);
    assert_eq!(rt.state().hud_btn_clicks, 1);

    rt.pointer_down(custom_left, PointerButton::Left);
    rt.pointer_up(custom_left, PointerButton::Left);
    assert_eq!(rt.state().hud_custom_downs, 1);

    rt.pointer_down(custom_sub_center, PointerButton::Left);
    rt.pointer_up(custom_sub_center, PointerButton::Left);
    assert_eq!(rt.state().hud_custom_sub_downs, 1);

    rt.pointer_down(raw_left, PointerButton::Left);
    rt.pointer_up(raw_left, PointerButton::Left);
    assert_eq!(rt.state().hud_raw_downs, 1);

    assert_eq!(
        rt.state().viewport_downs,
        0,
        "HUD clicks must never leak to underlying CustomViewport"
    );

    rt.pointer_down(vp_blank, PointerButton::Left);
    rt.pointer_up(vp_blank, PointerButton::Left);
    assert_eq!(
        rt.state().viewport_downs,
        1,
        "clicking uncovered CustomViewport region inside WindowOverlay must hit viewport"
    );
}

// =============================================================================
// 2. 祖先 InteractiveHit 零反杀不变量（Flow 幽灵窗 & WindowOverlay 全屏主舞台）
// =============================================================================

#[test]
fn custom_viewport_depth_floor_prevents_ancestor_interactive_hit_hijack_in_flow_and_window_overlay()
{
    const GHOST_FRAME_KEY: u64 = 0x2588_0201;
    const GHOST_INNER_KEY: u64 = 0x2588_0202;
    const FLOW_VP_PLAIN_KEY: u64 = 0x2588_0203;
    const FLOW_VP_OVERLAY_KEY: u64 = 0x2588_0204;
    const OVERLAY_ROOT_KEY: u64 = 0x2588_0210;
    const SPACE_STAGE_KEY: u64 = 0x2588_0211;
    const SPACE_VP_KEY: u64 = 0x2588_0212;

    // 场景 A：Flow 层（模拟 Quick Peek 幽灵窗带 .fill_color(...) 外框 + 交互祖先容器）
    struct FlowGhostApp;
    impl Application for FlowGhostApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                GHOST_FRAME_KEY,
                RawNodeDesc::container()
                    .column()
                    .gap(12.0)
                    .padding(Edges::all(12.0))
                    .size(460.0, 420.0)
                    .fill_color(FillColor::Rgba([28, 28, 32, 240])),
                |frame| {
                    frame.container(
                        GHOST_INNER_KEY,
                        RawNodeDesc::container()
                            .column()
                            .gap(12.0)
                            .padding(Edges::all(8.0))
                            .fill_token(u32::from(Token::SURFACE_RAISED.raw()))
                            .flags(NodeFlags::INTERACTIVE),
                        |inner| {
                            inner.custom_viewport(
                                FLOW_VP_PLAIN_KEY,
                                CustomViewportDesc::new(ViewportId::new(911))
                                    .with_size(Vec2::new(360.0, 160.0))
                                    .with_interactive(true)
                                    .with_z(10),
                            );
                            inner.custom_viewport_with_overlay(
                                FLOW_VP_OVERLAY_KEY,
                                RawNodeDesc::container().size(360.0, 160.0),
                                CustomViewportDesc::new(ViewportId::new(912))
                                    .with_size(Vec2::new(360.0, 160.0))
                                    .with_interactive(true)
                                    .with_z(0),
                                |_hud| {},
                            );
                        },
                    );
                },
            );
        }
    }

    let mut rt_flow = AppRuntime::new(FlowGhostApp, Vec2::new(600.0, 500.0));
    let _ = rt_flow.frame(1.0 / 60.0);

    let (_, ghost_frame_z, _) = hit_info(&rt_flow, GHOST_FRAME_KEY);
    let (_, ghost_inner_z, _) = hit_info(&rt_flow, GHOST_INNER_KEY);

    for vp_key in [FLOW_VP_PLAIN_KEY, FLOW_VP_OVERLAY_KEY] {
        let (_, vp_z, vp_bounds) = hit_info(&rt_flow, vp_key);
        assert!(
            vp_z > ghost_frame_z && vp_z > ghost_inner_z,
            "Flow CustomViewport {vp_key:#x} hit z={vp_z} must strictly exceed ancestor fill/interactive hits ({ghost_frame_z}, {ghost_inner_z})"
        );
        let picked = rt_flow.router().pick(vp_bounds.center());
        assert_eq!(
            picked.map(|r| r.node),
            Some(vp_key),
            "HitRouter::pick inside Flow filled/interactive ancestor must pick CustomViewport {vp_key:#x}"
        );
    }
    assert!(rt_flow.last_frame_layer_tier_overflows().is_empty());

    // 场景 B：WindowOverlay 层（模拟 Space 全屏主舞台带 NodeFlags::INTERACTIVE + .fill_token）
    #[derive(Default)]
    struct SpaceStageState {
        stage_downs: usize,
        viewport_downs: usize,
    }

    struct SpaceStageApp;
    impl Application for SpaceStageApp {
        type State = SpaceStageState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            SpaceStageState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::PointerDown { target, .. } if target == Some(SPACE_STAGE_KEY) => {
                    state.stage_downs += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::PointerDown { target, .. } if target == Some(SPACE_VP_KEY) => {
                    state.viewport_downs += 1;
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.window_content_overlay(
                WindowContentOverlayDesc::new(OVERLAY_ROOT_KEY)
                    .full_window()
                    .opaque_occludes_background(true),
                |ov, _bounds| {
                    ov.container(
                        SPACE_STAGE_KEY,
                        RawNodeDesc::container()
                            .column()
                            .padding(Edges::all(20.0))
                            .size(640.0, 440.0)
                            .fill_token(u32::from(Token::SURFACE.raw()))
                            .flags(NodeFlags::INTERACTIVE),
                        |stage| {
                            stage.custom_viewport_with_overlay(
                                SPACE_VP_KEY,
                                RawNodeDesc::container().size(560.0, 360.0),
                                CustomViewportDesc::new(ViewportId::new(913))
                                    .with_size(Vec2::new(560.0, 360.0))
                                    .with_interactive(true)
                                    .with_z(10),
                                |_hud| {},
                            );
                        },
                    );
                },
            );
        }
    }

    let mut rt_space = AppRuntime::new(SpaceStageApp, Vec2::new(800.0, 600.0));
    let _ = rt_space.frame(1.0 / 60.0);

    let (_, stage_z, _) = hit_info(&rt_space, SPACE_STAGE_KEY);
    let (_, space_vp_z, space_vp_bounds) = hit_info(&rt_space, SPACE_VP_KEY);
    assert!(
        space_vp_z > stage_z,
        "WindowOverlay CustomViewport hit z={space_vp_z} must strictly exceed interactive stage ancestor z={stage_z}"
    );

    let vp_center = space_vp_bounds.center();
    assert_eq!(
        rt_space.router().pick(vp_center).map(|r| r.node),
        Some(SPACE_VP_KEY),
        "HitRouter::pick inside Space WindowOverlay stage must pick CustomViewport, not ancestor stage"
    );

    rt_space.pointer_down(vp_center, PointerButton::Left);
    rt_space.pointer_up(vp_center, PointerButton::Left);
    assert_eq!(rt_space.state().viewport_downs, 1);
    assert_eq!(
        rt_space.state().stage_downs,
        0,
        "ancestor interactive stage must not hijack pointer events targeting child CustomViewport"
    );
    assert!(rt_space.last_frame_layer_tier_overflows().is_empty());
}

// =============================================================================
// 3. 深层嵌套（70 层，base_depth_z = 480 饱和边界）零反杀不变量
// =============================================================================

#[test]
fn custom_viewport_depth_floor_holds_at_deep_nesting_saturation_boundary() {
    const OVERLAY_ROOT_KEY: u64 = 0x2588_0300;
    const NEST_BASE_KEY: u64 = 0x2588_0310;
    const DEEP_ANCESTOR_KEY: u64 = 0x2588_03FF;
    const DEEP_VP_KEY: u64 = 0x2588_0400;

    fn nest_containers(
        ui: &mut ViewBuilder<'_>,
        remaining: u16,
        idx: u16,
        leaf: impl FnOnce(&mut ViewBuilder<'_>),
    ) {
        if remaining == 0 {
            leaf(ui);
            return;
        }
        let key = if remaining == 1 {
            DEEP_ANCESTOR_KEY
        } else {
            NEST_BASE_KEY + u64::from(idx)
        };
        let desc = if remaining == 1 {
            RawNodeDesc::container()
                .size(320.0, 220.0)
                .fill_token(u32::from(Token::SURFACE_RAISED.raw()))
                .flags(NodeFlags::INTERACTIVE)
        } else {
            RawNodeDesc::container().size(320.0, 220.0)
        };
        ui.container(key, desc, |child| {
            nest_containers(child, remaining - 1, idx + 1, leaf);
        });
    }

    struct DeepNestApp;
    impl Application for DeepNestApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.window_content_overlay(
                WindowContentOverlayDesc::new(OVERLAY_ROOT_KEY)
                    .full_window()
                    .opaque_occludes_background(true),
                |ov, _bounds| {
                    nest_containers(ov, 70, 0, |leaf| {
                        leaf.custom_viewport(
                            DEEP_VP_KEY,
                            CustomViewportDesc::new(ViewportId::new(921))
                                .with_size(Vec2::new(320.0, 220.0))
                                .with_interactive(true)
                                .with_z(10),
                        );
                    });
                },
            );
        }
    }

    let mut rt = AppRuntime::new(DeepNestApp, Vec2::new(480.0, 360.0));
    let _ = rt.frame(1.0 / 60.0);

    let (_, ancestor_z, _) = hit_info(&rt, DEEP_ANCESTOR_KEY);
    let (_, vp_z, vp_bounds) = hit_info(&rt, DEEP_VP_KEY);

    // 70 层嵌套在浮层域原子包络内触发 +52（4 + 48）上限，子视口保底 +53 仍严格压过饱和祖先。
    assert_eq!(
        ancestor_z,
        u32::from(WINDOW_CONTENT_OVERLAY_Z_BASE + 52),
        "70-level portal ancestor must saturate at z_base + 52"
    );
    assert_eq!(
        vp_z,
        u32::from(WINDOW_CONTENT_OVERLAY_Z_BASE + 53),
        "child CustomViewport must floor at z_base + 53 to beat saturated portal ancestor"
    );
    assert_eq!(
        rt.router().pick(vp_bounds.center()).map(|r| r.node),
        Some(DEEP_VP_KEY),
        "HitRouter::pick must still select child CustomViewport at depth saturation boundary"
    );
    assert!(rt.last_frame_layer_tier_overflows().is_empty());
}

// =============================================================================
// 4. 跨 ZBand 边界不变量 & 同带高净空外围 Chrome 严格偏序
// =============================================================================

#[test]
fn window_overlay_outer_chrome_popup_and_modal_strict_z_band_ordering() {
    const OVERLAY_ROOT_KEY: u64 = 0x2588_0500;
    const STAGE_KEY: u64 = 0x2588_0501;
    const VP_KEY: u64 = 0x2588_0502;
    const HUD_BTN_KEY: u64 = 0x2588_0503;
    const HUD_CUSTOM_KEY: u64 = 0x2588_0504;
    const CHROME_PANEL_KEY: u64 = 0x2588_0510;
    const CHROME_BTN_KEY: u64 = 0x2588_0511;
    const POPUP_FLYOUT_KEY: u64 = 0x2588_0520;
    const POPUP_BTN_KEY: u64 = 0x2588_0521;
    const MODAL_ROOT_KEY: u64 = 0x2588_0530;
    const MODAL_CARD_KEY: u64 = 0x2588_0531;
    const MODAL_BTN_KEY: u64 = 0x2588_0532;

    const OUTER_CHROME_Z_BASE: u16 = WINDOW_CONTENT_OVERLAY_Z_BASE + 600;

    struct CrossBandApp {
        show_popup: bool,
        show_modal: bool,
    }

    impl Application for CrossBandApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.window_content_overlay(
                WindowContentOverlayDesc::new(OVERLAY_ROOT_KEY)
                    .full_window()
                    .opaque_occludes_background(true),
                |ov, _bounds| {
                    // 1. 底层交互主舞台 + CustomViewport + 内建 HUD（覆盖左上 (0..720, 0..520)）
                    ov.container(
                        STAGE_KEY,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(0.0, 0.0, 720.0, 520.0)
                            .fill_token(u32::from(Token::SURFACE.raw()))
                            .flags(NodeFlags::INTERACTIVE),
                        |stage| {
                            stage.custom_viewport_with_overlay(
                                VP_KEY,
                                RawNodeDesc::container()
                                    .column()
                                    .gap(8.0)
                                    .padding(Edges::all(20.0))
                                    .size(720.0, 520.0),
                                CustomViewportDesc::new(ViewportId::new(931))
                                    .with_size(Vec2::new(720.0, 520.0))
                                    .with_interactive(true)
                                    .with_z(10),
                                |hud| {
                                    hud.button(
                                        HUD_BTN_KEY,
                                        ButtonDesc::new(
                                            Rect::new(0.0, 0.0, 200.0, 40.0),
                                            "Built-in HUD Button",
                                        ),
                                    );
                                    hud.custom_layout_widget(
                                        HUD_CUSTOM_KEY,
                                        RawNodeDesc::container().size(200.0, 40.0),
                                        |emit_ctx, _text_ctx| WidgetOutput {
                                            primitives: vec![surface(
                                                emit_ctx.rect,
                                                4.0,
                                                Token::SURFACE_RAISED,
                                                1,
                                            )],
                                            hit: Some(HitRegion::new(
                                                emit_ctx.key,
                                                CONTROL_LAYER,
                                                1,
                                                emit_ctx.rect,
                                            )),
                                            ..Default::default()
                                        },
                                    );
                                },
                            );
                        },
                    );

                    // 2. 同带高净空外围 Chrome（z_base + 600 = 1620），特意与内建 HUD 按钮重叠
                    ov.container(
                        CHROME_PANEL_KEY,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(20.0, 20.0, 200.0, 40.0)
                            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                                OUTER_CHROME_Z_BASE,
                            )))
                            .portal_root()
                            .fill_token(u32::from(Token::SURFACE_RAISED.raw())),
                        |chrome| {
                            chrome.button(
                                CHROME_BTN_KEY,
                                ButtonDesc::new(
                                    Rect::new(0.0, 0.0, 200.0, 40.0),
                                    "Outer Chrome Action",
                                ),
                            );
                        },
                    );
                },
            );

            // 3. 上层 Popup（LayerTier::TransientPopup >= 10_000），覆盖同一重叠点 (16..256, 16..136)
            if self.show_popup {
                ui.flyout_simple(
                    POPUP_FLYOUT_KEY,
                    FlyoutDesc::floating(Vec2::new(16.0, 16.0), 240.0)
                        .with_height(unbound_app::FlyoutExtent::fixed(120.0))
                        .with_kind(OverlayKind::Popover),
                    |popup| {
                        popup.button(
                            POPUP_BTN_KEY,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 200.0, 40.0), "Popup Action"),
                        );
                    },
                );
            }

            // 4. 上层 Modal（LayerTier::ModalStack >= 50_000），覆盖整个窗口
            if self.show_modal {
                let modal = StandardModal::new(MODAL_ROOT_KEY, ModalSizePreset::Md)
                    .card_key(MODAL_CARD_KEY)
                    .title("Confirm Modal");
                ui.modal(modal, |body| {
                    body.button(
                        MODAL_BTN_KEY,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 160.0, 36.0), "Modal Confirm"),
                    );
                });
            }
        }
    }

    // 阶段 1：仅 WindowOverlay（验证 主舞台 < CustomViewport < 内建 HUD < 同带高净空外围 Chrome <= 9_999）
    let mut rt_chrome = AppRuntime::new(
        CrossBandApp {
            show_popup: false,
            show_modal: false,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt_chrome.frame(1.0 / 60.0);

    let (_, stage_z, _) = hit_info(&rt_chrome, STAGE_KEY);
    let (_, vp_z, _) = hit_info(&rt_chrome, VP_KEY);
    let (_, hud_btn_z, _) = hit_info(&rt_chrome, HUD_BTN_KEY);
    let (_, hud_custom_z, _) = hit_info(&rt_chrome, HUD_CUSTOM_KEY);
    let (_, chrome_btn_z, chrome_btn_bounds) = hit_info(&rt_chrome, CHROME_BTN_KEY);

    let (_, vp_max_z, _) = node_prim_z_range(&rt_chrome, VP_KEY);
    let (hud_btn_min_z, hud_btn_max_z, _) = node_prim_z_range(&rt_chrome, HUD_BTN_KEY);
    let (hud_custom_min_z, hud_custom_max_z, _) = node_prim_z_range(&rt_chrome, HUD_CUSTOM_KEY);
    let (chrome_btn_min_z, chrome_btn_max_z, _) = node_prim_z_range(&rt_chrome, CHROME_BTN_KEY);

    assert!(
        stage_z < vp_z
            && vp_z < hud_custom_z
            && vp_z < hud_btn_z
            && hud_custom_z < chrome_btn_z
            && hud_btn_z < chrome_btn_z
            && chrome_btn_z <= u32::from(LayerTier::GlobalIsland.max()),
        "hit ordering violated: stage={stage_z} vp={vp_z} hud_custom={hud_custom_z} hud_btn={hud_btn_z} chrome_btn={chrome_btn_z}"
    );
    assert!(
        vp_max_z < hud_custom_min_z
            && vp_max_z < hud_btn_min_z
            && hud_custom_max_z < chrome_btn_min_z
            && hud_btn_max_z < chrome_btn_min_z
            && chrome_btn_max_z <= LayerTier::GlobalIsland.max(),
        "primitive ordering violated: vp_max={vp_max_z} hud_custom=({hud_custom_min_z}..={hud_custom_max_z}) hud_btn=({hud_btn_min_z}..={hud_btn_max_z}) chrome=({chrome_btn_min_z}..={chrome_btn_max_z})"
    );

    assert_eq!(
        rt_chrome
            .router()
            .pick(chrome_btn_bounds.center())
            .map(|r| r.node),
        Some(CHROME_BTN_KEY),
        "high-headroom same-band outer Chrome must beat CustomViewport and built-in HUD at overlap point"
    );
    assert!(rt_chrome.last_frame_layer_tier_overflows().is_empty());

    // 阶段 2：开启 Popup（验证 Popup 恒定压过 WindowOverlay 视口、内建 HUD 与高净空外围 Chrome）
    let mut rt_popup = AppRuntime::new(
        CrossBandApp {
            show_popup: true,
            show_modal: false,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt_popup.frame(1.0 / 60.0);

    let (_, chrome_max_z_p, _) = node_prim_z_range(&rt_popup, CHROME_BTN_KEY);
    let (popup_btn_min_z, popup_btn_max_z, _) = node_prim_z_range(&rt_popup, POPUP_BTN_KEY);
    let (_, popup_btn_z, popup_btn_bounds) = hit_info(&rt_popup, POPUP_BTN_KEY);
    let (_, chrome_btn_z_p, _) = hit_info(&rt_popup, CHROME_BTN_KEY);

    assert!(
        popup_btn_min_z >= LayerTier::TRANSIENT_POPUP_BASE
            && popup_btn_max_z <= LayerTier::TransientPopup.max()
            && popup_btn_min_z > chrome_max_z_p,
        "Popup primitives ({popup_btn_min_z}..={popup_btn_max_z}) must strictly beat WindowOverlay Chrome ({chrome_max_z_p})"
    );
    assert!(
        popup_btn_z >= u32::from(LayerTier::TRANSIENT_POPUP_BASE) && popup_btn_z > chrome_btn_z_p,
        "Popup hit z={popup_btn_z} must strictly beat WindowOverlay Chrome hit z={chrome_btn_z_p}"
    );
    assert_eq!(
        rt_popup
            .router()
            .pick(popup_btn_bounds.center())
            .map(|r| r.node),
        Some(POPUP_BTN_KEY),
        "Popup button must intercept pointer above WindowOverlay Chrome, HUD, and CustomViewport"
    );
    assert!(rt_popup.last_frame_layer_tier_overflows().is_empty());

    // 阶段 3：开启 Modal（验证 Modal 恒定压过 WindowOverlay 全部层级与 Popup）
    let mut rt_modal = AppRuntime::new(
        CrossBandApp {
            show_popup: true,
            show_modal: true,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt_modal.frame(1.0 / 60.0);
    let _ = rt_modal.frame(1.0 / 60.0);

    let (_, popup_max_z_m, _) = node_prim_z_range(&rt_modal, POPUP_BTN_KEY);
    let (modal_btn_min_z, modal_btn_max_z, _) = node_prim_z_range(&rt_modal, MODAL_BTN_KEY);
    let (_, modal_btn_z, modal_btn_bounds) = hit_info(&rt_modal, MODAL_BTN_KEY);
    let (_, popup_btn_z_m, _) = hit_info(&rt_modal, POPUP_BTN_KEY);

    assert!(
        modal_btn_min_z >= LayerTier::MODAL_STACK_BASE
            && modal_btn_max_z <= LayerTier::ModalStack.max()
            && modal_btn_min_z > popup_max_z_m,
        "Modal primitives ({modal_btn_min_z}..={modal_btn_max_z}) must strictly beat Popup ({popup_max_z_m})"
    );
    assert!(
        modal_btn_z >= u32::from(LayerTier::MODAL_STACK_BASE) && modal_btn_z > popup_btn_z_m,
        "Modal hit z={modal_btn_z} must strictly beat Popup hit z={popup_btn_z_m}"
    );
    assert_eq!(
        rt_modal
            .router()
            .pick(modal_btn_bounds.center())
            .map(|r| r.node),
        Some(MODAL_BTN_KEY),
        "Modal button must intercept pointer above Popup and WindowOverlay"
    );
    // 即使点击位于 Modal 卡片外、原本覆盖 CustomViewport/HUD 的遮罩区域，也不得穿透到底层视口或 HUD。
    let scrim_probe = Vec2::new(40.0, 40.0);
    let scrim_pick = rt_modal.router().pick(scrim_probe);
    assert!(
        scrim_pick.is_some_and(|r| r.z >= u32::from(LayerTier::MODAL_STACK_BASE)),
        "Modal scrim must block pointer from reaching underlying WindowOverlay/Popup at {scrim_probe:?}, got {scrim_pick:?}"
    );
    assert!(rt_modal.last_frame_layer_tier_overflows().is_empty());
}

// =============================================================================
// 5. 贴顶封顶不越界（z_base = 9_995）& overlay 内嵌套高带 Popup 不被误降级
// =============================================================================

#[test]
fn custom_viewport_overlay_clamps_near_band_ceiling_and_preserves_nested_higher_band_popup() {
    const CEILING_ROOT: u64 = 0x2588_0600;
    const CEILING_VP: u64 = 0x2588_0601;
    const CEILING_HUD_CUSTOM: u64 = 0x2588_0602;
    const CEILING_HUD_RAW: u64 = 0x2588_0603;

    // 路径 A：贴顶基准 z_base = 9_995，视口与 HUD 均封顶在 WindowOverlay.max() (9_999)，绝不进入 Popup (10_000)。
    struct CeilingClampApp;
    impl Application for CeilingClampApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let near_ceiling = LayerTier::IMMERSIVE_STAGE_MAX - 4;
            ui.window_content_overlay(
                WindowContentOverlayDesc::new(CEILING_ROOT)
                    .full_window()
                    .opaque_occludes_background(true)
                    .z_index(near_ceiling),
                |ov, _bounds| {
                    ov.custom_viewport_with_overlay(
                        CEILING_VP,
                        RawNodeDesc::container()
                            .column()
                            .padding(Edges::all(12.0))
                            .size(400.0, 260.0),
                        CustomViewportDesc::new(ViewportId::new(941))
                            .with_size(Vec2::new(400.0, 260.0))
                            .with_interactive(true)
                            .with_z(690),
                        |hud| {
                            hud.custom_layout_widget(
                                CEILING_HUD_CUSTOM,
                                RawNodeDesc::container().size(140.0, 36.0),
                                |emit_ctx, _text_ctx| WidgetOutput {
                                    primitives: vec![surface(
                                        emit_ctx.rect,
                                        4.0,
                                        Token::SURFACE_RAISED,
                                        1,
                                    )],
                                    icons: vec![IconDrawCommand::centered(
                                        IconSource::fluent(FluentIcon::ChevronDown),
                                        Rect::new(
                                            emit_ctx.rect.origin.x + 8.0,
                                            emit_ctx.rect.origin.y + 10.0,
                                            16.0,
                                            16.0,
                                        ),
                                        16.0,
                                        IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(1),
                                    )],
                                    hit: Some(HitRegion::new(
                                        emit_ctx.key,
                                        CONTROL_LAYER,
                                        1,
                                        emit_ctx.rect,
                                    )),
                                    ..Default::default()
                                },
                            );

                            let raw_rect = Rect::new(20.0, 90.0, 120.0, 32.0);
                            hud.push(
                                CEILING_HUD_RAW,
                                WidgetOutput {
                                    primitives: vec![surface(raw_rect, 4.0, Token::ACCENT, 1)],
                                    hit: Some(HitRegion::new(
                                        CEILING_HUD_RAW,
                                        HitLayer::TransientPopup,
                                        1,
                                        raw_rect,
                                    )),
                                    ..Default::default()
                                },
                            );
                        },
                    );
                },
            );
        }
    }

    let mut rt_ceiling = AppRuntime::new(CeilingClampApp, Vec2::new(600.0, 400.0));
    let _ = rt_ceiling.frame(1.0 / 60.0);

    let band_max = LayerTier::ImmersiveStage.max();
    let (vp_min_z, vp_max_z, _) = node_prim_z_range(&rt_ceiling, CEILING_VP);
    assert!(
        vp_min_z <= band_max && vp_max_z <= band_max,
        "near-ceiling viewport ({vp_min_z}..={vp_max_z}) must clamp within ImmersiveStage.max() ({band_max})"
    );
    for key in [CEILING_HUD_CUSTOM, CEILING_HUD_RAW] {
        let (min_z, max_z, _) = node_prim_z_range(&rt_ceiling, key);
        assert!(
            min_z > vp_min_z && max_z <= band_max,
            "near-ceiling HUD {key:#x} ({min_z}..={max_z}) must stay above viewport surface ({vp_min_z}) and <= {band_max}"
        );
        let (_, hit_z, _) = hit_info(&rt_ceiling, key);
        assert!(
            hit_z <= u32::from(band_max),
            "near-ceiling HUD hit {key:#x} z={hit_z} must not leak into GlobalIsland ({})",
            LayerTier::GLOBAL_ISLAND_BASE
        );
    }
    assert!(
        rt_ceiling.last_frame_layer_tier_overflows().is_empty(),
        "near-ceiling clamp must not trigger LayerTier overflow diagnostics: {:?}",
        rt_ceiling.last_frame_layer_tier_overflows()
    );

    // 路径 B：在 WindowOverlay 的 custom_viewport_with_overlay 闭包内直接嵌套 Popup 浮层，
    // 验证 lift_custom_viewport_overlay_z 仅抬升同带节点，绝不将高带 Popup 误降级或钳制。
    const NESTED_ROOT: u64 = 0x2588_0610;
    const NESTED_VP: u64 = 0x2588_0611;
    const NESTED_HUD_BTN: u64 = 0x2588_0612;
    const NESTED_POPUP_FLYOUT: u64 = 0x2588_0613;
    const NESTED_POPUP_BTN: u64 = 0x2588_0614;

    struct NestedPopupInOverlayApp;
    impl Application for NestedPopupInOverlayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.window_content_overlay(
                WindowContentOverlayDesc::new(NESTED_ROOT)
                    .full_window()
                    .opaque_occludes_background(true),
                |ov, _bounds| {
                    ov.custom_viewport_with_overlay(
                        NESTED_VP,
                        RawNodeDesc::container()
                            .column()
                            .padding(Edges::all(12.0))
                            .size(480.0, 320.0),
                        CustomViewportDesc::new(ViewportId::new(942))
                            .with_size(Vec2::new(480.0, 320.0))
                            .with_interactive(true)
                            .with_z(10),
                        |hud| {
                            hud.button(
                                NESTED_HUD_BTN,
                                ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "HUD Menu"),
                            );
                            hud.flyout_simple(
                                NESTED_POPUP_FLYOUT,
                                FlyoutDesc::floating(Vec2::new(12.0, 12.0), 180.0)
                                    .with_height(unbound_app::FlyoutExtent::fixed(90.0))
                                    .with_kind(OverlayKind::Popover),
                                |popup| {
                                    popup.button(
                                        NESTED_POPUP_BTN,
                                        ButtonDesc::new(
                                            Rect::new(0.0, 0.0, 140.0, 32.0),
                                            "Nested Popup Item",
                                        ),
                                    );
                                },
                            );
                        },
                    );
                },
            );
        }
    }

    let mut rt_nested = AppRuntime::new(NestedPopupInOverlayApp, Vec2::new(600.0, 400.0));
    let _ = rt_nested.frame(1.0 / 60.0);

    let (_, hud_max_z, _) = node_prim_z_range(&rt_nested, NESTED_HUD_BTN);
    let (popup_min_z, popup_max_z, _) = node_prim_z_range(&rt_nested, NESTED_POPUP_BTN);
    let (_, popup_hit_z, popup_bounds) = hit_info(&rt_nested, NESTED_POPUP_BTN);

    assert!(
        hud_max_z <= LayerTier::GlobalIsland.max(),
        "same-band HUD max z ({hud_max_z}) must stay in LayerTier::GlobalIsland"
    );
    assert!(
        popup_min_z >= LayerTier::TRANSIENT_POPUP_BASE
            && popup_max_z <= LayerTier::TransientPopup.max(),
        "nested Popup primitives ({popup_min_z}..={popup_max_z}) must remain in LayerTier::TransientPopup"
    );
    assert!(
        popup_hit_z >= u32::from(LayerTier::TRANSIENT_POPUP_BASE),
        "nested Popup hit z={popup_hit_z} must remain >= POPUP_BASE"
    );
    assert_eq!(
        rt_nested
            .router()
            .pick(popup_bounds.center())
            .map(|r| r.node),
        Some(NESTED_POPUP_BTN),
        "nested Popup inside custom_viewport_with_overlay must win hit testing"
    );
    assert!(rt_nested.last_frame_layer_tier_overflows().is_empty());
}

// =============================================================================
// 6. Popup / Modal / TopMost 多 ZBand 等价类内建 HUD 带内抬升
// =============================================================================

#[test]
fn custom_viewport_overlay_lifts_hud_across_popup_modal_and_topmost_bands() {
    const ROOT_KEY: u64 = 0x2588_0700;
    const VP_KEY: u64 = 0x2588_0701;
    const HUD_BTN_KEY: u64 = 0x2588_0702;
    const HUD_CUSTOM_KEY: u64 = 0x2588_0703;

    struct BandHostApp {
        z_base: u16,
    }

    impl Application for BandHostApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .absolute()
                    .bounds(16.0, 16.0, 420.0, 280.0)
                    .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                        self.z_base,
                    )))
                    .portal_root()
                    .fill_token(u32::from(Token::SURFACE.raw()))
                    .flags(NodeFlags::INTERACTIVE),
                |portal| {
                    portal.custom_viewport_with_overlay(
                        VP_KEY,
                        RawNodeDesc::container()
                            .column()
                            .gap(8.0)
                            .padding(Edges::all(10.0))
                            .size(400.0, 260.0),
                        CustomViewportDesc::new(ViewportId::new(951))
                            .with_size(Vec2::new(400.0, 260.0))
                            .with_interactive(true)
                            .with_z(10),
                        |hud| {
                            hud.button(
                                HUD_BTN_KEY,
                                ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Band HUD"),
                            );
                            hud.custom_layout_widget(
                                HUD_CUSTOM_KEY,
                                RawNodeDesc::container().size(140.0, 36.0),
                                |emit_ctx, _text_ctx| WidgetOutput {
                                    primitives: vec![surface(
                                        emit_ctx.rect,
                                        4.0,
                                        Token::SURFACE_RAISED,
                                        1,
                                    )],
                                    icons: vec![IconDrawCommand::centered(
                                        IconSource::fluent(FluentIcon::Home),
                                        Rect::new(
                                            emit_ctx.rect.origin.x + 8.0,
                                            emit_ctx.rect.origin.y + 10.0,
                                            16.0,
                                            16.0,
                                        ),
                                        16.0,
                                        IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(1),
                                    )],
                                    hit: Some(HitRegion::new(
                                        emit_ctx.key,
                                        CONTROL_LAYER,
                                        1,
                                        emit_ctx.rect,
                                    )),
                                    ..Default::default()
                                },
                            );
                        },
                    );
                },
            );
        }
    }

    for (band, z_base) in [
        (LayerTier::TransientPopup, LayerTier::TRANSIENT_POPUP_BASE),
        (LayerTier::ModalStack, LayerTier::MODAL_STACK_BASE),
        (LayerTier::TopMost, LayerTier::TOP_MOST_BASE),
    ] {
        let mut rt = AppRuntime::new(BandHostApp { z_base }, Vec2::new(600.0, 400.0));
        let _ = rt.frame(1.0 / 60.0);

        let (_, root_z, _) = hit_info(&rt, ROOT_KEY);
        let (_, vp_z, _) = hit_info(&rt, VP_KEY);
        let (vp_min_z, vp_max_z, _) = node_prim_z_range(&rt, VP_KEY);

        assert!(
            vp_min_z >= band.base() && vp_max_z <= band.max(),
            "{band:?}: viewport primitives ({vp_min_z}..={vp_max_z}) must stay within band"
        );
        assert!(
            vp_z > root_z,
            "{band:?}: viewport hit z={vp_z} must exceed interactive portal root z={root_z}"
        );

        for hud_key in [HUD_BTN_KEY, HUD_CUSTOM_KEY] {
            let (min_z, max_z, _) = node_prim_z_range(&rt, hud_key);
            let (_, hit_z, bounds) = hit_info(&rt, hud_key);
            assert!(
                min_z > vp_max_z && max_z <= band.max(),
                "{band:?}: HUD {hud_key:#x} primitives ({min_z}..={max_z}) must be strictly above viewport ({vp_max_z}) and <= {}",
                band.max()
            );
            assert!(
                hit_z > vp_z && hit_z <= u32::from(band.max()),
                "{band:?}: HUD {hud_key:#x} hit z={hit_z} must be strictly above viewport hit z={vp_z} and <= {}",
                band.max()
            );
            assert_eq!(
                rt.router().pick(bounds.center()).map(|r| r.node),
                Some(hud_key),
                "{band:?}: HitRouter::pick must select HUD {hud_key:#x}"
            );
        }

        assert!(
            rt.last_frame_layer_tier_overflows().is_empty(),
            "{band:?}: must not trigger LayerTier overflow diagnostics: {:?}",
            rt.last_frame_layer_tier_overflows()
        );
    }
}
