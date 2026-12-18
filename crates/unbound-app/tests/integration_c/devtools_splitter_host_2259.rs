//! 工单 #2259：DevToolsHost 外边缘与内部分割条悬停高亮、拖拽高亮、双击复位及键盘/A11y 增量调节集成测试。

use unbound_a11y::A11yAction;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, EventOutcome, Modifiers, ViewBuilder,
};
use unbound_devtools::{
    DEVTOOLS_DEFAULT_BOTTOM_HEIGHT, DEVTOOLS_DEFAULT_RIGHT_WIDTH, DEVTOOLS_DEFAULT_SPLIT_RATIO,
    DEVTOOLS_FRAME_DEFAULT_LEFT_SPLIT_RATIO, DEVTOOLS_FRAME_DEFAULT_RIGHT_SPLIT_RATIO,
    DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO, DevToolsDockSide, DevToolsPanel,
    devtools_frame_left_splitter_key, devtools_frame_right_splitter_key,
    devtools_resize_handle_key, devtools_splitter_handle_key,
};
use unbound_input::{CursorKind, FocusId, PointerButton};
use unbound_math::Vec2;

const VIEWPORT: Vec2 = Vec2::new(1400.0, 860.0);

struct EmptyApp;

impl Application for EmptyApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
}

fn new_runtime(panel: DevToolsPanel, dock: DevToolsDockSide) -> AppRuntime<EmptyApp> {
    let mut rt = AppRuntime::new(EmptyApp, VIEWPORT);
    let _ = rt.toggle_devtools();
    {
        let dt = rt.devtools_state_mut();
        dt.active_panel = panel;
        dt.dock = dock;
    }
    let _ = rt.frame(0.0);
    rt
}

#[test]
fn devtools_host_edge_resize_hover_drag_double_click_reset_and_keyboard_step() {
    for panel in [
        DevToolsPanel::Elements,
        DevToolsPanel::Performance,
        DevToolsPanel::Console,
        DevToolsPanel::Vram,
        DevToolsPanel::Frame,
    ] {
        let mut rt = new_runtime(panel, DevToolsDockSide::Right);
        let handle_rect = rt
            .inspector()
            .last_panel_layout()
            .expect("panel layout missing")
            .resize_handle_rect;
        let center = handle_rect.center();

        // 1. 悬停热区接通 hovered_key。
        let _ = rt.pointer_move(center);
        assert_eq!(
            rt.devtools_state().hovered_key,
            Some(devtools_resize_handle_key()),
            "panel={panel:?}: hovering edge handle must populate hovered_key"
        );

        // 2. 拖拽改变抽屉宽度，resizing 置 true，松手归零。
        let initial_w = rt.devtools_state().panel_size;
        let _ = rt.pointer_down(center, PointerButton::Left);
        assert!(rt.devtools_state().resizing);
        let _ = rt.pointer_move(Vec2::new(center.x - 80.0, center.y));
        assert!(
            rt.devtools_state().panel_size > initial_w + 50.0,
            "panel={panel:?}: dragging Right edge handle left must widen panel"
        );
        let _ = rt.pointer_up(Vec2::new(center.x - 80.0, center.y), PointerButton::Left);
        assert!(!rt.devtools_state().resizing);

        // 3. 推进超过 350ms 后在最新热区上双击 -> 复位默认宽度。
        let _ = rt.frame(0.5);
        let new_center = rt
            .inspector()
            .last_panel_layout()
            .expect("panel layout missing")
            .resize_handle_rect
            .center();
        let _ = rt.pointer_down(new_center, PointerButton::Left);
        let _ = rt.pointer_up(new_center, PointerButton::Left);
        let _ = rt.frame(0.05);
        let _ = rt.pointer_down(new_center, PointerButton::Left);
        let _ = rt.pointer_up(new_center, PointerButton::Left);
        assert!(
            (rt.devtools_state().panel_size - DEVTOOLS_DEFAULT_RIGHT_WIDTH).abs() < 1.0,
            "panel={panel:?}: double-clicking edge handle must reset to default width, got {}",
            rt.devtools_state().panel_size
        );

        // 4. 键盘方向键增减与 Home 复位 + A11y Increment/Decrement。
        rt.focus_devtools_for_test(FocusId::new(devtools_resize_handle_key()));
        let before_key = rt.devtools_state().panel_size;
        let _ = rt.key_with_repeat(AppKey::Left, true, Modifiers::default(), false);
        assert!(
            rt.devtools_state().panel_size > before_key,
            "panel={panel:?}: Left arrow on Right-docked edge handle must widen panel"
        );
        let _ = rt.key_with_repeat(AppKey::Home, true, Modifiers::default(), false);
        assert!(
            (rt.devtools_state().panel_size - DEVTOOLS_DEFAULT_RIGHT_WIDTH).abs() < 1.0,
            "panel={panel:?}: Home key must reset edge handle to default width"
        );
        assert!(rt.handle_devtools_splitter_a11y_action(
            devtools_resize_handle_key(),
            A11yAction::Increment
        ));
        assert!(rt.devtools_state().panel_size > DEVTOOLS_DEFAULT_RIGHT_WIDTH);
        assert!(rt.handle_devtools_splitter_a11y_action(
            devtools_resize_handle_key(),
            A11yAction::Decrement
        ));
        assert!((rt.devtools_state().panel_size - DEVTOOLS_DEFAULT_RIGHT_WIDTH).abs() < 1.0);
    }

    // Bottom 停靠双击复位高度。
    let mut rt_bottom = new_runtime(DevToolsPanel::Elements, DevToolsDockSide::Bottom);
    rt_bottom.devtools_state_mut().panel_size = 400.0;
    let _ = rt_bottom.frame(0.5);
    let center = rt_bottom
        .inspector()
        .last_panel_layout()
        .expect("bottom layout missing")
        .resize_handle_rect
        .center();
    let _ = rt_bottom.pointer_down(center, PointerButton::Left);
    let _ = rt_bottom.pointer_up(center, PointerButton::Left);
    let _ = rt_bottom.frame(0.05);
    let _ = rt_bottom.pointer_down(center, PointerButton::Left);
    let _ = rt_bottom.pointer_up(center, PointerButton::Left);
    assert!(
        (rt_bottom.devtools_state().panel_size - DEVTOOLS_DEFAULT_BOTTOM_HEIGHT).abs() < 1.0,
        "double-clicking bottom edge handle must reset height to default"
    );
}

#[test]
fn devtools_host_internal_splitters_hover_drag_double_click_reset_and_keyboard() {
    // 1. Elements 内部分割条
    {
        let mut rt = new_runtime(DevToolsPanel::Elements, DevToolsDockSide::Right);
        let center = rt
            .inspector()
            .last_panel_layout()
            .expect("elements layout missing")
            .splitter_rect
            .center();
        let _ = rt.pointer_move(center);
        assert_eq!(
            rt.devtools_state().hovered_key,
            Some(devtools_splitter_handle_key())
        );
        let _ = rt.pointer_down(center, PointerButton::Left);
        assert!(rt.devtools_state().splitting);
        let _ = rt.pointer_move(Vec2::new(center.x, center.y + 80.0));
        assert!(rt.devtools_state().split_ratio > DEVTOOLS_DEFAULT_SPLIT_RATIO + 0.05);
        let _ = rt.pointer_up(Vec2::new(center.x, center.y + 80.0), PointerButton::Left);
        assert!(!rt.devtools_state().splitting);

        let _ = rt.frame(0.5);
        let next_center = rt
            .inspector()
            .last_panel_layout()
            .expect("elements layout missing")
            .splitter_rect
            .center();
        let _ = rt.pointer_down(next_center, PointerButton::Left);
        let _ = rt.pointer_up(next_center, PointerButton::Left);
        let _ = rt.frame(0.05);
        let _ = rt.pointer_down(next_center, PointerButton::Left);
        let _ = rt.pointer_up(next_center, PointerButton::Left);
        assert!((rt.devtools_state().split_ratio - DEVTOOLS_DEFAULT_SPLIT_RATIO).abs() < 1e-4);
    }

    // 2. VRAM 内部分割条（拖拽改 vram.split_ratio + 双击复位 + 键盘微调）
    {
        let mut rt = new_runtime(DevToolsPanel::Vram, DevToolsDockSide::Right);
        let center = rt
            .inspector()
            .last_panel_layout()
            .expect("vram layout missing")
            .splitter_rect
            .center();
        let _ = rt.pointer_move(center);
        assert_eq!(
            rt.devtools_state().hovered_key,
            Some(devtools_splitter_handle_key())
        );
        let _ = rt.pointer_down(center, PointerButton::Left);
        assert!(rt.devtools_state().splitting);
        let _ = rt.pointer_move(Vec2::new(center.x, center.y + 70.0));
        assert!(
            rt.devtools_state().vram.split_ratio > DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO + 0.05,
            "dragging VRAM internal splitter must update vram.split_ratio"
        );
        let _ = rt.pointer_up(Vec2::new(center.x, center.y + 70.0), PointerButton::Left);
        assert!(!rt.devtools_state().splitting);

        let _ = rt.frame(0.5);
        let next_center = rt
            .inspector()
            .last_panel_layout()
            .expect("vram layout missing")
            .splitter_rect
            .center();
        let _ = rt.pointer_down(next_center, PointerButton::Left);
        let _ = rt.pointer_up(next_center, PointerButton::Left);
        let _ = rt.frame(0.05);
        let _ = rt.pointer_down(next_center, PointerButton::Left);
        let _ = rt.pointer_up(next_center, PointerButton::Left);
        assert!(
            (rt.devtools_state().vram.split_ratio - DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO).abs() < 1e-4
        );

        rt.focus_devtools_for_test(FocusId::new(devtools_splitter_handle_key()));
        let _ = rt.key_with_repeat(AppKey::Down, true, Modifiers::default(), false);
        assert!(rt.devtools_state().vram.split_ratio > DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO);
        let _ = rt.key_with_repeat(AppKey::Home, true, Modifiers::default(), false);
        assert!(
            (rt.devtools_state().vram.split_ratio - DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO).abs() < 1e-4
        );
    }

    // 3. Frame 左右双分割条（宽屏）
    {
        let mut rt = new_runtime(DevToolsPanel::Frame, DevToolsDockSide::Right);
        rt.devtools_state_mut().panel_size = 980.0;
        let _ = rt.frame(0.5);
        let fl = rt
            .inspector()
            .last_frame_layout()
            .expect("frame layout missing")
            .clone();

        // 左分割条拖拽与双击复位
        let left_c = fl.left_splitter_rect.center();
        let _ = rt.pointer_move(left_c);
        assert_eq!(
            rt.devtools_state().hovered_key,
            Some(devtools_frame_left_splitter_key())
        );
        let _ = rt.pointer_down(left_c, PointerButton::Left);
        assert!(rt.devtools_state().frame_left_splitting);
        let _ = rt.pointer_move(Vec2::new(left_c.x + 80.0, left_c.y));
        assert!(
            rt.devtools_state().frame.left_split_ratio
                > DEVTOOLS_FRAME_DEFAULT_LEFT_SPLIT_RATIO + 0.04
        );
        let _ = rt.pointer_up(Vec2::new(left_c.x + 80.0, left_c.y), PointerButton::Left);
        assert!(!rt.devtools_state().frame_left_splitting);

        let _ = rt.frame(0.5);
        let left_c2 = rt
            .inspector()
            .last_frame_layout()
            .expect("frame layout missing")
            .left_splitter_rect
            .center();
        let _ = rt.pointer_down(left_c2, PointerButton::Left);
        let _ = rt.pointer_up(left_c2, PointerButton::Left);
        let _ = rt.frame(0.05);
        let _ = rt.pointer_down(left_c2, PointerButton::Left);
        let _ = rt.pointer_up(left_c2, PointerButton::Left);
        assert!(
            (rt.devtools_state().frame.left_split_ratio - DEVTOOLS_FRAME_DEFAULT_LEFT_SPLIT_RATIO)
                .abs()
                < 1e-4
        );

        // 右分割条键盘微调与 A11y Increment/Decrement
        rt.focus_devtools_for_test(FocusId::new(devtools_frame_right_splitter_key()));
        let _ = rt.key_with_repeat(AppKey::Left, true, Modifiers::default(), false);
        assert!(
            rt.devtools_state().frame.right_split_ratio > DEVTOOLS_FRAME_DEFAULT_RIGHT_SPLIT_RATIO
        );
        let _ = rt.key_with_repeat(AppKey::Home, true, Modifiers::default(), false);
        assert!(
            (rt.devtools_state().frame.right_split_ratio
                - DEVTOOLS_FRAME_DEFAULT_RIGHT_SPLIT_RATIO)
                .abs()
                < 1e-4
        );
        assert!(rt.handle_devtools_splitter_a11y_action(
            devtools_frame_right_splitter_key(),
            A11yAction::Increment
        ));
        assert!(
            rt.devtools_state().frame.right_split_ratio > DEVTOOLS_FRAME_DEFAULT_RIGHT_SPLIT_RATIO
        );
    }
}

#[test]
fn undocked_devtools_semantics_exposes_splitter_role_and_handles_increment_decrement() {
    let mut rt = new_runtime(DevToolsPanel::Elements, DevToolsDockSide::Undocked);
    let mut text_engine = unbound_text::TextEngine::new();
    let mut glyph_cache = unbound_text::GlyphCache::new();
    let _ = rt.render_undocked_devtools_frame(
        Vec2::new(900.0, 600.0),
        1.0,
        &mut text_engine,
        &mut glyph_cache,
    );
    let update = rt
        .take_devtools_accessibility_update(1.0, "DevTools", (900.0, 600.0))
        .expect("undocked a11y update missing");
    let splitter_key = devtools_splitter_handle_key();
    let found_splitter = update
        .nodes
        .iter()
        .any(|(id, node)| id.0 == splitter_key && format!("{:?}", node.role()) == "Splitter");
    assert!(
        found_splitter,
        "undocked DevTools a11y tree must expose Role::Splitter for internal splitter"
    );

    let before = rt.devtools_state().split_ratio;
    assert!(rt.handle_undocked_devtools_a11y_action(splitter_key, A11yAction::Increment, None));
    assert!(rt.devtools_state().split_ratio > before);
    assert!(rt.handle_undocked_devtools_a11y_action(splitter_key, A11yAction::Decrement, None));
    assert!((rt.devtools_state().split_ratio - before).abs() < 1e-4);
}

#[test]
fn vram_wide_docked_right_splitter_drag_keeps_east_west_cursor() {
    let mut rt = new_runtime(DevToolsPanel::Vram, DevToolsDockSide::Right);
    rt.devtools_state_mut().panel_size = 860.0;
    let _ = rt.frame(1.0 / 60.0);

    let splitter_rect = rt
        .inspector()
        .last_panel_layout()
        .expect("vram layout missing")
        .splitter_rect;
    assert!(
        splitter_rect.size.x < splitter_rect.size.y,
        "wide VRAM panel (>=720px) must lay out a vertical splitter bar, got {:?}",
        splitter_rect
    );
    let center = splitter_rect.center();
    let _ = rt.pointer_move(center);
    let _ = rt.pointer_down(center, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(center.x + 24.0, center.y));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.cursor(),
        CursorKind::ResizeEastWest,
        "dragging wide VRAM vertical splitter while docked Right must keep ResizeEastWest cursor"
    );
    let _ = rt.pointer_up(Vec2::new(center.x + 24.0, center.y), PointerButton::Left);
}
