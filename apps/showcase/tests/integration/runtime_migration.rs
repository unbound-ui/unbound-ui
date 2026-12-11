//! 通过通用应用运行时驱动 showcase。
//!
//! 窗口宿主不再拥有场景 diff：`AppRuntime` 负责重建帧、将其与上一帧做 diff
//! 并报告上传计划。这些测试在无 GPU 情况下精确验证该路径。
//!

use unbound_app::AppRuntime;
use unbound_math::Vec2;
use unbound_widgets::diff::SceneDiff;

use showcase::pages::PageId;
use showcase::runtime_app::GalleryRuntime;

fn runtime() -> AppRuntime<GalleryRuntime> {
    AppRuntime::new(GalleryRuntime::new(), Vec2::new(1280.0, 800.0))
}

#[test]
fn the_first_frame_builds_the_whole_scene() {
    let mut runtime = runtime();
    let report = runtime.frame(0.0);
    assert!(report.primitives > 0, "the shell painted nothing");
    assert_eq!(
        report.diff,
        SceneDiff::Whole,
        "the first frame has no predecessor to patch"
    );
    assert!(
        runtime.scene().focus_tree().node_count() > 0,
        "the tab order must reach the runtime"
    );
    assert!(
        runtime.scene().semantics.pending() > 0,
        "the semantic tree must reach the runtime"
    );
}

#[test]
fn a_frame_without_changes_uploads_nothing() {
    let mut runtime = runtime();
    let _ = runtime.frame(0.0);
    let idle = runtime.frame(0.0);
    assert_eq!(idle.diff, SceneDiff::Identical);
    assert_eq!(idle.bytes, 0);
}

#[test]
fn navigating_rebuilds_and_reports_a_new_scene() {
    let mut runtime = runtime();
    let _ = runtime.frame(0.0);
    runtime
        .application_mut()
        .shell_mut()
        .navigate(PageId::Telemetry);
    // 宿主在 reducer 之外做出的变更必须显式宣告，就像窗口外壳对缩放和窗口外框所做的那样。
    //
    runtime.invalidate();
    let moved = runtime.frame(0.0);
    assert_ne!(moved.diff, SceneDiff::Identical);
    assert!(moved.primitives > 0);
}

#[test]
fn zooming_reflows_for_the_smaller_logical_viewport() {
    let mut runtime = runtime();
    let _ = runtime.frame(0.0);
    let wide = runtime.application().shell().layout.content.size.x;

    // 放大时物理尺寸除以有效缩放，因此宿主交给运行时一个更小的逻辑视口。
    // 页面必须按该视口重新布局，而不是保留旧几何并发生溢出。
    //
    runtime.resize(Vec2::new(640.0, 400.0));
    let _ = runtime.frame(0.0);
    let narrow = runtime.application().shell().layout.content.size.x;

    assert!(narrow < wide, "the page did not reflow: {narrow} >= {wide}");
    assert!(
        (runtime.application().shell().layout.viewport.size.x - 640.0).abs() < 1.0,
        "the shell laid out for a stale viewport"
    );
}

#[test]
fn an_accessibility_click_reaches_the_shell() {
    let mut runtime = runtime();
    let _ = runtime.frame(0.0);
    // 导航行注册了稳定标识；即使从未发生过指针事件，点击 Telemetry 行也必须触发导航。
    //
    let node = showcase::target::id(showcase::target::Target::NavPage(
        PageId::Telemetry.index() as u8
    ));
    runtime.a11y(node, unbound_a11y::A11yAction::Click, None);
    let _ = runtime.frame(0.0);
    assert_eq!(
        runtime.application().shell().state.active_page,
        PageId::Telemetry
    );
}

#[test]
fn showcase_sidebar_and_component_page_support_middle_mouse_auto_scroll() {
    use showcase::pages::PageId;
    use showcase::runtime_app::GalleryRuntime;
    use unbound_app::AppRuntime;
    use unbound_input::PointerButton;
    use unbound_math::Vec2;

    let mut rt = AppRuntime::new(GalleryRuntime::new(), Vec2::new(1280.0, 560.0));
    rt.application_mut().navigate(PageId::Buttons);
    let _ = rt.frame(0.0);

    // 1. 组件页中键自动滚动：按下中键并向下拖拽，页面 content_scroll 推进。
    let page_pt = rt.app().layout.content.center();
    rt.pointer_down(page_pt, PointerButton::Middle);
    assert!(
        rt.is_auto_scrolling(),
        "middle-click on showcase component page must start auto-scroll"
    );
    rt.pointer_move(Vec2::new(page_pt.x, page_pt.y + 80.0));
    rt.tick(0.12);
    let _ = rt.frame(0.12);
    assert!(
        rt.app().state.content_scroll > 5.0,
        "component page must scroll during middle-mouse auto-scroll, got {}",
        rt.app().state.content_scroll
    );
    rt.pointer_up(
        Vec2::new(page_pt.x, page_pt.y + 80.0),
        PointerButton::Middle,
    );
    assert!(!rt.is_auto_scrolling());

    // 2. 侧边栏（NavigationView）在较矮窗口下溢出时同样支持中键自动滚动。
    let nav_vp = rt.app().nav_layout.menu_viewport_rect;
    assert!(
        rt.app().nav_view.scroll_max > 0.0,
        "sidebar should overflow at 560px viewport height"
    );
    let nav_pt = nav_vp.center();
    rt.pointer_down(nav_pt, PointerButton::Middle);
    assert!(
        rt.is_auto_scrolling(),
        "middle-click on showcase sidebar must start auto-scroll"
    );
    rt.pointer_move(Vec2::new(nav_pt.x, nav_pt.y + 80.0));
    rt.tick(0.12);
    let _ = rt.frame(0.24);
    assert!(
        rt.app().nav_view.scroll_offset > 5.0,
        "sidebar nav_view must scroll during middle-mouse auto-scroll, got {}",
        rt.app().nav_view.scroll_offset
    );
    rt.pointer_up(Vec2::new(nav_pt.x, nav_pt.y + 80.0), PointerButton::Middle);
    assert!(!rt.is_auto_scrolling());
}

#[test]
fn runtime_content_scrollbar_drag_moves_page_smoothly_and_clears_resize_border() {
    use showcase::shell::CONTENT_SCROLL_AREA_ID;
    use showcase::target::{self, Target};
    use unbound_input::PointerButton;

    let mut rt = AppRuntime::new(GalleryRuntime::new(), Vec2::new(1280.0, 640.0));
    rt.application_mut().navigate(PageId::Buttons);
    let _ = rt.frame(0.0);

    let bar_node = target::id(Target::ContentScrollbar);
    let bar = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == bar_node)
        .expect("content scrollbar hit region must be registered")
        .bounds;
    assert!(
        bar.max().x <= 1280.0 - 6.0 + 0.01,
        "content scrollbar hit right {} must stay clear of 6px resize border",
        bar.max().x
    );
    assert_eq!(rt.app().state.content_scroll, 0.0);

    // 点击在蓝色滑块中轴，跨过 drag_slop 连续向下拖拽。
    let grab = Vec2::new(bar.center().x, bar.origin.y + 12.0);
    rt.pointer_move(grab);
    rt.pointer_down(grab, PointerButton::Left);
    let _ = rt.frame(0.0);

    let mut prev = 0.0;
    for step in 1..=8 {
        let pt = Vec2::new(grab.x, grab.y + step as f32 * 24.0);
        rt.pointer_move(pt);
        let _ = rt.frame(0.0);
        let scroll = rt.app().state.content_scroll;
        assert!(
            scroll > prev,
            "step {step}: content_scroll {scroll} must advance past {prev}"
        );
        assert!(
            (rt.context().scroll_offset(CONTENT_SCROLL_AREA_ID).y - scroll).abs() < 1.0,
            "runtime ScrollState must stay in sync with showcase content_scroll"
        );
        prev = scroll;
    }

    let end_pt = Vec2::new(grab.x, grab.y + 8.0 * 24.0);
    rt.pointer_up(end_pt, PointerButton::Left);
    let _ = rt.frame(0.0);
    let after_release = rt.app().state.content_scroll;
    assert!(after_release > 50.0);

    // 松手后再移动指针不应继续拖动页面。
    rt.pointer_move(Vec2::new(grab.x, bar.origin.y + 4.0));
    let _ = rt.frame(0.0);
    assert!(
        (rt.app().state.content_scroll - after_release).abs() < 0.01,
        "pointer move after release must not drag content_scroll"
    );
}

#[test]
fn runtime_sidebar_nav_scrollbar_drag_keeps_expanded_and_scrolls() {
    use showcase::shell::{NAV_SCROLL_AREA_ID, NAV_SCROLLBAR_THUMB_NODE};
    use unbound_input::PointerButton;

    let mut rt = AppRuntime::new(GalleryRuntime::new(), Vec2::new(1280.0, 520.0));
    rt.application_mut().nav_view.animations_enabled = false;
    let _ = rt.frame(0.0);
    assert!(
        rt.app().nav_view.scroll_max > 0.0,
        "sidebar menu must overflow at 520px viewport height"
    );

    let thumb = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == NAV_SCROLLBAR_THUMB_NODE)
        .expect("nav scrollbar thumb hit region must exist")
        .bounds;
    let start = thumb.center();
    rt.pointer_move(start);
    rt.pointer_down(start, PointerButton::Left);
    assert!(
        rt.app().nav_view.scrollbar_drag.is_some(),
        "pressing nav scrollbar thumb must enter nav_view scrollbar drag"
    );

    // 拖拽期间故意横向移出 12px 轨道，验证滚动推进且滚动条维持展开态。
    let dragged = Vec2::new(start.x + 80.0, start.y + 120.0);
    rt.pointer_move(dragged);
    let _ = rt.frame(0.0);
    assert!(
        rt.app().nav_view.scroll_offset > 10.0,
        "dragging nav scrollbar thumb must scroll sidebar, got {}",
        rt.app().nav_view.scroll_offset
    );
    assert!(
        (rt.context().scroll_offset(NAV_SCROLL_AREA_ID).y - rt.app().nav_view.scroll_offset).abs()
            < 1.0,
        "nav_view scroll_offset must match runtime ScrollState"
    );
    assert!(
        rt.app().nav_view.scrollbar_drag.is_some(),
        "nav scrollbar must keep active drag state even outside track x"
    );

    rt.pointer_up(dragged, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(
        rt.app().nav_view.scrollbar_drag.is_none(),
        "releasing left button must end nav scrollbar drag"
    );
}

#[test]
fn runtime_component_scroll_widgets_support_mouse_drag_and_wheel() {
    use showcase::pages::DemoKind;
    use unbound_input::PointerButton;
    use unbound_widgets::WidgetCatalogId;

    let mut rt = AppRuntime::new(GalleryRuntime::new(), Vec2::new(1280.0, 800.0));

    for widget_id in [
        WidgetCatalogId::ScrollView,
        WidgetCatalogId::ScrollViewer,
        WidgetCatalogId::AnnotatedScrollBar,
    ] {
        rt.application_mut().navigate_to_component(widget_id);
        rt.invalidate();
        let _ = rt.frame(0.0);

        let card = PageId::Components
            .examples()
            .iter()
            .position(|ex| matches!(ex.demo, DemoKind::Component { id } if id == widget_id))
            .expect("component card must exist");
        let spec = PageId::Components.examples()[card].knobs[0];
        rt.application_mut()
            .state
            .set_knob(PageId::Components, card, 0, 10.0);
        rt.invalidate();
        let _ = rt.frame(0.0);

        let stage = rt
            .app()
            .state
            .sandbox
            .stage_rect(widget_id)
            .expect("component stage rect must be recorded");
        let track_x = match widget_id {
            WidgetCatalogId::AnnotatedScrollBar => {
                stage.origin.x + (stage.size.x - 16.0).max(0.0) * 0.72 + 8.0
            }
            _ => stage.max().x - 8.0,
        };
        let press_pt = Vec2::new(track_x, stage.origin.y + 20.0);
        let drag_pt = Vec2::new(track_x, stage.max().y - 12.0);

        rt.pointer_move(press_pt);
        rt.pointer_down(press_pt, PointerButton::Left);
        rt.pointer_move(drag_pt);
        let _ = rt.frame(0.0);

        let after_drag = rt.app().state.knob(PageId::Components, card, 0, &spec);
        assert!(
            after_drag > 50.0,
            "{widget_id:?}: dragging scrollbar thumb down must increase knob(0), got {after_drag}"
        );

        rt.pointer_up(drag_pt, PointerButton::Left);
        rt.pointer_move(press_pt);
        let _ = rt.frame(0.0);
        let after_release = rt.app().state.knob(PageId::Components, card, 0, &spec);
        assert!(
            (after_release - after_drag).abs() < 0.01,
            "{widget_id:?}: pointer move after release must not drag"
        );

        if matches!(
            widget_id,
            WidgetCatalogId::ScrollView | WidgetCatalogId::ScrollViewer
        ) {
            rt.wheel(stage.center(), Vec2::new(0.0, 2.0));
            let _ = rt.frame(0.0);
            let after_wheel = rt.app().state.knob(PageId::Components, card, 0, &spec);
            assert!(
                after_wheel < after_release,
                "{widget_id:?}: scrolling wheel up must decrease offset ({after_release} -> {after_wheel})"
            );
        }
    }
}
