//! Showcase 独立停靠演示中轴分割条、展厅布局容器页与 Parity 夹具契约集成测试。

use accesskit::Role;
use showcase::parity_fixtures::emit_wct_grid_splitter_fixture;
use showcase::standalone_demo::{
    DemoSessionHub, NODE_DOCK_SPLITTER, StandaloneDemoApp, StandaloneDemoKind,
};
use unbound_a11y::A11yAction;
use unbound_app::{AppEvent, AppKey, AppRuntime, Locale, Modifiers};
use unbound_input::{CursorKind, HitRegion, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::ergonomics::TextCtx;
use unbound_widgets::{CONTROL_LAYER, ControlState, PointerPhase, SPLIT_DIVIDER, SPLIT_HANDLE};

fn build_docking_runtime() -> AppRuntime<StandaloneDemoApp> {
    let hub = DemoSessionHub::new();
    let app = StandaloneDemoApp::new(StandaloneDemoKind::Docking, hub, Locale::EnUs, false);
    let mut rt = AppRuntime::new(app, Vec2::new(1100.0, 700.0));
    let _ = rt.frame(0.016);
    rt
}

fn splitter_region(rt: &AppRuntime<StandaloneDemoApp>) -> HitRegion {
    rt.app()
        .regions()
        .iter()
        .find(|region| region.node == NODE_DOCK_SPLITTER)
        .cloned()
        .expect("docking stage must emit NODE_DOCK_SPLITTER hit region")
}

fn splitter_primitives(
    rt: &AppRuntime<StandaloneDemoApp>,
) -> &[unbound_gpu::data::GpuPrimitiveInstance] {
    let (start, end) = rt
        .app()
        .node_span(NODE_DOCK_SPLITTER)
        .expect("NODE_DOCK_SPLITTER must record primitive span");
    &rt.app().scene().primitives[start as usize..end as usize]
}

#[test]
fn standalone_docking_splitter_uses_official_emit_splitter_bar_geometry_and_a11y() {
    let rt = build_docking_runtime();

    let region = splitter_region(&rt);
    assert!((region.bounds.size.x - SPLIT_HANDLE).abs() < 1e-4);
    assert_eq!(region.layer, CONTROL_LAYER);
    assert_eq!(region.cursor, Some(CursorKind::ResizeEastWest));

    // 官方 emit_splitter_bar（Center + Dots + idle_visible=true）输出 1 条细线 + 3 个圆点抓手。
    let prims = splitter_primitives(&rt);
    assert_eq!(prims.len(), 4);
    assert!((prims[0].size[0] - SPLIT_DIVIDER).abs() < 1e-4);
    assert_eq!(prims[0].fill_token_or_uv, Token::DIVIDER.raw() as u32);
    for dot in &prims[1..] {
        assert_eq!(dot.fill_token_or_uv, Token::OUTLINE.raw() as u32);
    }

    // 完整 Role::Splitter 无障碍语义（含数值范围、百分比文本与 Increment/Decrement）。
    let a11y = rt
        .app()
        .semantics()
        .get(NODE_DOCK_SPLITTER)
        .expect("NODE_DOCK_SPLITTER must exist in semantics tree");
    assert_eq!(a11y.role, Role::Splitter);
    assert_eq!(a11y.numeric_value, Some(50.0));
    assert_eq!(a11y.min_numeric_value, Some(25.0));
    assert_eq!(a11y.max_numeric_value, Some(75.0));
    assert_eq!(a11y.value, "50%");
    assert!(a11y.actions.contains(A11yAction::Click));
    assert!(a11y.actions.contains(A11yAction::Increment));
    assert!(a11y.actions.contains(A11yAction::Decrement));
}

#[test]
fn standalone_docking_splitter_hover_drag_snap_and_double_click_reset() {
    let mut rt = build_docking_runtime();
    let initial_region = splitter_region(&rt);
    let center = Vec2::new(
        initial_region.bounds.origin.x + initial_region.bounds.size.x * 0.5,
        initial_region.bounds.origin.y + initial_region.bounds.size.y * 0.5,
    );

    // 1. 悬停高亮：2px PRIMARY，图元总数保持恒定（4）。
    let _ = rt.pointer_move(center);
    let _ = rt.frame(0.016);
    let hover_prims = splitter_primitives(&rt);
    assert_eq!(hover_prims.len(), 4);
    assert!((hover_prims[0].size[0] - 2.0).abs() < 1e-4);
    assert_eq!(hover_prims[0].fill_token_or_uv, Token::PRIMARY.raw() as u32);

    // 2. 向右拖拽远离等分中点：比例增大、未磁吸、保持 2px PRIMARY。
    let dragged_x = center.x + 140.0;
    rt.dispatch(AppEvent::PointerDown {
        pos: center,
        target: Some(NODE_DOCK_SPLITTER),
        button: PointerButton::Left,
        click_count: 1,
    });
    rt.dispatch(AppEvent::Drag {
        node: NODE_DOCK_SPLITTER,
        pos: Vec2::new(dragged_x, center.y),
        delta: Vec2::new(140.0, 0.0),
    });
    let _ = rt.frame(0.016);
    assert!(rt.app().dock_split_ratio() > 0.6);
    assert!(!rt.app().dock_splitter_snapped());
    let drag_prims = splitter_primitives(&rt);
    assert_eq!(drag_prims.len(), 4);
    assert!((drag_prims[0].size[0] - 2.0).abs() < 1e-4);
    assert_eq!(drag_prims[0].fill_token_or_uv, Token::PRIMARY.raw() as u32);

    // 3. 拖回接近等分中点（阈值内）：触发等分磁吸 0.5 与 3px PRIMARY 视觉反馈。
    rt.dispatch(AppEvent::Drag {
        node: NODE_DOCK_SPLITTER,
        pos: Vec2::new(center.x + 4.0, center.y),
        delta: Vec2::new(-136.0, 0.0),
    });
    let _ = rt.frame(0.016);
    assert!((rt.app().dock_split_ratio() - 0.5).abs() < 1e-4);
    assert!(rt.app().dock_splitter_snapped());
    let snapped_prims = splitter_primitives(&rt);
    assert_eq!(snapped_prims.len(), 4);
    assert!((snapped_prims[0].size[0] - 3.0).abs() < 1e-4);
    assert_eq!(
        snapped_prims[0].fill_token_or_uv,
        Token::PRIMARY.raw() as u32
    );

    // 4. 拖离后松手，再双击分隔条：直接复位至 0.5 并清除磁吸态。
    rt.dispatch(AppEvent::Drag {
        node: NODE_DOCK_SPLITTER,
        pos: Vec2::new(dragged_x, center.y),
        delta: Vec2::new(136.0, 0.0),
    });
    rt.dispatch(AppEvent::PointerUp {
        pos: Vec2::new(dragged_x, center.y),
        target: Some(NODE_DOCK_SPLITTER),
        button: PointerButton::Left,
    });
    let _ = rt.frame(0.016);
    assert!(rt.app().dock_split_ratio() > 0.6);
    assert!(!rt.app().dock_splitter_snapped());

    rt.dispatch(AppEvent::DoubleClick {
        node: NODE_DOCK_SPLITTER,
        pos: Vec2::new(dragged_x, center.y),
    });
    let _ = rt.frame(0.016);
    assert!((rt.app().dock_split_ratio() - 0.5).abs() < 1e-4);
    assert!(!rt.app().dock_splitter_snapped());
    let a11y = rt
        .app()
        .semantics()
        .get(NODE_DOCK_SPLITTER)
        .expect("a11y node after reset");
    assert_eq!(a11y.value, "50%");
}

#[test]
fn standalone_docking_splitter_a11y_increment_decrement_and_keyboard() {
    let mut rt = build_docking_runtime();

    rt.dispatch(AppEvent::A11y {
        target: NODE_DOCK_SPLITTER,
        action: A11yAction::Increment,
        value: None,
    });
    let _ = rt.frame(0.016);
    assert!((rt.app().dock_split_ratio() - 0.55).abs() < 1e-4);

    rt.dispatch(AppEvent::A11y {
        target: NODE_DOCK_SPLITTER,
        action: A11yAction::Decrement,
        value: None,
    });
    rt.dispatch(AppEvent::A11y {
        target: NODE_DOCK_SPLITTER,
        action: A11yAction::Decrement,
        value: None,
    });
    let _ = rt.frame(0.016);
    assert!((rt.app().dock_split_ratio() - 0.45).abs() < 1e-4);

    // 聚焦分隔条后方向键微调也应按 5% 步进生效。
    let _ = rt.a11y(NODE_DOCK_SPLITTER, A11yAction::Focus, None);
    rt.dispatch(AppEvent::Key {
        key: AppKey::Right,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    let _ = rt.frame(0.016);
    assert!((rt.app().dock_split_ratio() - 0.50).abs() < 1e-4);
}

#[test]
fn parity_grid_splitter_fixture_preserves_pill_grip_and_constant_primitives() {
    let mut engine = unbound_text::TextEngine::new();
    let mut cache = unbound_text::GlyphCache::new();
    let rect = Rect::new(0.0, 0.0, 240.0, 120.0);

    let idle = {
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        emit_wct_grid_splitter_fixture(100, rect, ControlState::default(), &mut text_ctx, 10)
    };
    let hovered = {
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        emit_wct_grid_splitter_fixture(
            100,
            rect,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut text_ctx,
            10,
        )
    };
    let disabled = {
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        emit_wct_grid_splitter_fixture(
            100,
            rect,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &mut text_ctx,
            10,
        )
    };

    assert_eq!(
        idle.output.primitives.len(),
        hovered.output.primitives.len()
    );
    assert_eq!(
        idle.output.primitives.len(),
        disabled.output.primitives.len()
    );
    let a11y = idle.output.a11y.expect("GridSplitter parity fixture a11y");
    assert_eq!(a11y.role, Role::Splitter);
    assert!(a11y.actions.contains(A11yAction::Increment));
    assert!(a11y.actions.contains(A11yAction::Decrement));
    let hit = idle.output.hit.expect("GridSplitter parity fixture hit");
    assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));
}
