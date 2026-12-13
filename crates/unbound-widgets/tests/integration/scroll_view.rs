//! 滚动视图与独立按需叠加滚动条集成测试：拾取、轨道翻页、滑块拖拽与裁剪/变换。
//!
//! 滚动视图是输出被拆分的控件：其自身图元（滚动条）不受任何裁剪，
//! 而所有**子**图元必须使用输出的裁剪与变换。独立叠加滚动条（`emit_scrollbar`）
//! 则完全不接管裁剪与变换，供任意复合组件直接挂载。

use unbound_headless::driver::TestApp;
use unbound_input::Router;
use unbound_math::{Rect, Vec2};
use unbound_widgets::button::ButtonDesc;
use unbound_widgets::scroll::{
    SCROLLBAR_EDGE_INSET, SCROLLBAR_IDLE_OPACITY, SCROLLBAR_THUMB_IDLE_WIDTH,
    SCROLLBAR_THUMB_WIDTH, SCROLLBAR_TRACK_CAPSULE_OPACITY, SCROLLBAR_WIDTH, ScrollBarDesc,
    ScrollBarVisibility, ScrollState, ScrollViewDesc, ScrollbarAxis, emit_scroll_view,
    emit_scrollbar, scrollbar_thumb_node, scrollbar_track_node, update_virtual_list,
};
use unbound_widgets::text_input::TextInputDesc;
use unbound_widgets::{ButtonWidget, ControlState, SceneCollector, TextInputWidget, WidgetDesc};

fn desc() -> ScrollViewDesc {
    ScrollViewDesc::new(Rect::new(0.0, 0.0, 400.0, 300.0), Vec2::new(400.0, 3000.0))
}

fn tab() -> ControlState {
    ControlState::default()
}

#[test]
fn the_wheel_over_the_viewport_targets_the_scroll_view() {
    let desc = desc();
    let state = ScrollState::new();
    let output = emit_scroll_view(90, &desc, &state, tab());

    let mut router = Router::default();
    router.set_regions(vec![
        output.output.hit.clone().expect("viewport hit"),
        output.hits.first().cloned().expect("thumb hit"),
    ]);

    let hits = router.wheel(Vec2::new(-120.0, 0.0), Vec2::new(200.0, 150.0));
    assert!(!hits.is_empty());
    assert!(hits.iter().any(|hit| hit.node == 90));
}

#[test]
fn the_scrollbar_thumb_is_pickable_and_draggable() {
    let desc = desc();
    let mut state = ScrollState::new();
    let thumb = emit_scroll_view(90, &desc, &state, tab())
        .hits
        .first()
        .cloned()
        .expect("content overflows, so the thumb exists");

    let mut app = TestApp::new((800.0, 600.0));
    app.install(vec![thumb.clone()], unbound_a11y::Semantics::new(90));
    assert_eq!(app.click(thumb.bounds.center()).clicked(), Some(thumb.node));

    // 按下滑块开始拖拽；向下移动会滚动内容。
    let start = thumb.bounds.center().y;
    state.begin_drag(ScrollbarAxis::Vertical, start);
    state.drag_to(&desc, start + 40.0);
    assert!(state.offset().y > 0.0);
    state.drag_to(&desc, start + 100_000.0);
    assert_eq!(state.offset().y, desc.max_offset().y);
    state.end_drag();
    assert!(state.dragging().is_none());
}

#[test]
fn the_clip_and_transform_stay_in_sync_with_the_offset() {
    let desc = desc();
    let mut state = ScrollState::new();
    state.jump_to(&desc, Vec2::new(0.0, 420.0));
    let output = emit_scroll_view(90, &desc, &state, tab());

    assert_eq!(output.clip.aabb_clip, [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(output.transform.translation, [0.0, -420.0]);
    assert!(
        output
            .output
            .hit
            .as_ref()
            .is_some_and(|hit| hit.bounds.contains_rect(&desc.rect))
    );
}

#[test]
fn scrolling_a_virtual_list_reuses_slots_instead_of_rebinding() {
    let desc = desc();
    let mut state = ScrollState::new();
    let mut list = unbound_world::virtualize::VirtualList::new(28.0, 1.0);
    let first = update_virtual_list(&mut list, &desc, &state);
    let budget = first.slots;

    state.jump_to(&desc, Vec2::new(0.0, 14.0));
    let second = update_virtual_list(&mut list, &desc, &state);
    assert!(second.update.offset_only);
    assert_eq!(second.update.rebound, 0);
    assert_eq!(second.slots, budget);
}

#[test]
fn a_disabled_scroll_view_still_emits_but_is_not_pickable() {
    let desc = desc();
    let state = ScrollState::new();
    let disabled = ControlState {
        disabled: true,
        ..ControlState::default()
    };
    let output = emit_scroll_view(90, &desc, &state, disabled);
    assert!(output.output.hit.is_some(), "the viewport still clips");
    assert!(!output.hits.is_empty());
}

#[test]
fn controls_inside_scroll_view_inherit_clip_and_transform() {
    let desc = desc();
    let mut state = ScrollState::new();
    state.jump_to(&desc, Vec2::new(0.0, 420.0));
    let scroll = emit_scroll_view(90, &desc, &state, tab());

    // 可见按钮位于内容空间 y = 460，输入框位于 y = 100。
    let button = ButtonWidget {
        node: 700,
        desc: ButtonDesc::new(Rect::new(20.0, 460.0, 120.0, 36.0), "Save"),
    };
    let field = TextInputWidget {
        node: 701,
        desc: TextInputDesc::new(Rect::new(20.0, 100.0, 200.0, 32.0)),
        edit: unbound_widgets::TextEditState::default(),
        visual: unbound_widgets::TextInputVisual::default(),
    };

    let mut collector = SceneCollector::new(1);
    collector.push_clip(scroll.clip, desc.rect);
    collector.push_transform(scroll.transform);
    collector.push(button.key(), button.emit(tab(), &mut []));
    collector.push(field.key(), field.emit(tab(), &mut []));
    collector.pop_transform();
    collector.pop_clip();

    assert_eq!(
        collector.clips.len(),
        3,
        "viewport clip + text input outer rounded clip + text content clip"
    );
    assert_eq!(collector.clips[0].aabb_clip, [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(collector.transforms.len(), 2, "identity + scroll");

    for key in [button.key(), field.key()] {
        let primitives = collector.span(key).expect("widget emitted");
        assert!(!primitives.is_empty());
        assert!(
            primitives.iter().all(|prim| prim.clip_idx != u32::MAX),
            "every primitive must inherit the viewport clip"
        );
        assert!(
            primitives.iter().all(|prim| prim.transform_idx == 1),
            "every primitive must follow the scroll transform"
        );
    }

    // 可见按钮在其屏幕位置仍可被拾取。
    let visible = Vec2::new(80.0, 460.0 - 420.0 + 18.0);
    assert_eq!(
        unbound_input::pick(&collector.regions, visible).map(|region| region.node),
        Some(button.key())
    );

    // 滚出视口上方的输入框会坍缩为空区域，无法再被拾取。
    let outside = Vec2::new(80.0, 100.0 - 420.0);
    assert_eq!(
        unbound_input::pick(&collector.regions, outside).map(|region| region.node),
        None
    );
}

#[test]
fn clicking_the_track_outside_the_thumb_pages_by_one_viewport() {
    let desc = desc();
    let mut state = ScrollState::new();
    let track = desc.track_rect(false);

    let below = Vec2::new(track.center().x, track.max().y - 4.0);
    assert!(state.page_at_track_click(&desc, below), "forward page");
    assert_eq!(state.target().y, desc.rect.height());

    state.jump_to(&desc, Vec2::new(0.0, desc.rect.height()));
    let above = Vec2::new(track.center().x, track.origin.y + 2.0);
    assert!(state.page_at_track_click(&desc, above), "backward page");
    assert_eq!(state.target().y, 0.0);
}

#[test]
fn clicking_the_thumb_or_outside_the_track_does_not_page() {
    let desc = desc();
    let mut state = ScrollState::new();
    state.jump_to(&desc, Vec2::new(0.0, 1500.0));
    let thumb = desc.thumb_rect(state.offset(), false);
    assert!(!state.page_at_track_click(&desc, thumb.center()));
    assert_eq!(state.target().y, 1500.0);

    assert!(!state.page_at_track_click(&desc, Vec2::new(-10.0, -10.0)));
    assert_eq!(state.target().y, 1500.0);
}

#[test]
fn scroll_into_view_targets_the_nearest_edge() {
    let desc = desc();
    let mut state = ScrollState::new();

    // 完全位于视口下方的子元素：使其底边与视口对齐。
    assert!(state.scroll_into_view(&desc, Rect::new(20.0, 460.0, 120.0, 36.0)));
    assert_eq!(state.target().y, 460.0 + 36.0 - desc.rect.height());

    // 完全位于视口上方的子元素：使其顶边与视口对齐。
    assert!(state.scroll_into_view(&desc, Rect::new(20.0, 50.0, 120.0, 36.0)));
    assert_eq!(state.target().y, 50.0);

    // 已可见的子元素：目标不移动。
    assert!(!state.scroll_into_view(&desc, Rect::new(20.0, 100.0, 120.0, 20.0)));
    assert_eq!(state.target().y, 50.0);
}

#[test]
fn a_fling_projects_the_release_velocity_into_the_target() {
    let desc = desc();
    let mut state = ScrollState::new();
    state.fling(&desc, Vec2::new(0.0, 1200.0));
    assert_eq!(state.target().y, 1200.0 * 0.25);
    assert_eq!(state.offset().y, 0.0, "only the target moves");
    assert!(state.is_animating());

    // 猛烈甩动最终精确停在内容末尾。
    state.fling(&desc, Vec2::new(0.0, 1_000_000.0));
    assert_eq!(state.target().y, desc.max_offset().y);

    state.jump_to(&desc, Vec2::ZERO);
    state.fling(&desc, Vec2::new(0.0, -500.0));
    assert_eq!(state.target().y, 0.0);
}

#[test]
fn collect_children_inherits_the_scroll_clip_and_transform() {
    let desc = desc();
    let mut state = ScrollState::new();
    state.jump_to(&desc, Vec2::new(0.0, 420.0));
    let scroll = emit_scroll_view(90, &desc, &state, tab());

    let button = ButtonWidget {
        node: 700,
        desc: ButtonDesc::new(Rect::new(20.0, 460.0, 120.0, 36.0), "Save"),
    };

    let mut collector = SceneCollector::new(1);
    scroll.collect_children(&mut collector, desc.rect, |collector| {
        collector.push(button.key(), button.emit(tab(), &mut []));
    });

    assert_eq!(collector.clips.len(), 1);
    assert_eq!(collector.transforms.len(), 2, "identity + scroll");
    let primitives = collector.span(button.key()).expect("button emitted");
    assert!(
        primitives
            .iter()
            .all(|primitive| primitive.clip_idx != u32::MAX)
    );
    assert!(
        primitives
            .iter()
            .all(|primitive| primitive.transform_idx == 1)
    );
}

#[test]
fn overlay_scrollbar_mounts_without_clip_or_transform_and_routes_thumb_and_track_hits() {
    let viewport = Rect::new(0.0, 0.0, 320.0, 240.0);
    let owner = 500_u64;
    let bar = ScrollBarDesc::vertical(viewport, 1200.0, 0.0);
    let out = emit_scrollbar(owner, &bar);
    let track = out.track_rect.expect("overflowing track rect");
    let thumb = out.thumb_rect.expect("overflowing thumb rect");

    let mut collector = SceneCollector::new(1);
    out.push_into(&mut collector, owner);

    // 独立叠加滚动条不推入额外裁剪与变换。
    assert!(collector.clips.is_empty());
    assert!(collector.transforms.is_empty(), "no extra transform pushed");
    assert_eq!(collector.regions.len(), 2, "thumb hit + track hit");

    // 点击滑块区域优先命中滑块节点；点击滑块下方轨道命中轨道节点并触发翻页。
    assert_eq!(
        unbound_input::pick(&collector.regions, thumb.center()).map(|r| r.node),
        Some(scrollbar_thumb_node(owner, ScrollbarAxis::Vertical))
    );
    let below_thumb = Vec2::new(track.center().x, track.max().y - 4.0);
    assert_eq!(
        unbound_input::pick(&collector.regions, below_thumb).map(|r| r.node),
        Some(scrollbar_track_node(owner, ScrollbarAxis::Vertical))
    );

    let paged = bar
        .page_offset_for_track_click(below_thumb)
        .expect("clicking track outside thumb pages down");
    assert_eq!(paged, viewport.height());

    // 拖拽滑块走完完整行程恰好抵达最大偏移量。
    let travel = track.height() - thumb.height();
    let dragged = bar.offset_for_drag(0.0, thumb.center().y, thumb.center().y + travel);
    assert!((dragged - bar.max_offset()).abs() < 1e-3);
}

#[test]
fn overlay_scrollbar_enforces_win11_auto_hidden_and_always_expanded_contracts() {
    let viewport = Rect::new(0.0, 0.0, 300.0, 200.0);

    // 1. 不溢出 = 0 图元、0 命中区。
    let no_overflow = emit_scrollbar(600, &ScrollBarDesc::vertical(viewport, 200.0, 0.0));
    assert!(no_overflow.is_empty());

    // 2. Auto 溢出静止态 = 轨道胶囊透明（保持稳定槽位）+ 贴右缘 2px 半透明细指示条 + 2 个命中区。
    let idle = emit_scrollbar(600, &ScrollBarDesc::vertical(viewport, 800.0, 0.0));
    let idle_track = idle.track_rect.expect("idle track rect");
    assert_eq!(idle.output.primitives.len(), 2);
    assert_eq!(idle.output.primitives[0].opacity(), 0.0);
    assert_eq!(
        idle.output.primitives[1].size[0],
        SCROLLBAR_THUMB_IDLE_WIDTH
    );
    assert!(
        (idle.output.primitives[1].local_pos[0]
            - (idle_track.max().x - SCROLLBAR_EDGE_INSET - SCROLLBAR_THUMB_IDLE_WIDTH))
            .abs()
            < 1e-3,
        "idle 2px vertical thumb must align to outer right edge of track"
    );
    assert!((idle.output.primitives[1].opacity() - SCROLLBAR_IDLE_OPACITY).abs() < 0.02);
    assert_eq!(idle.hits.len(), 2);

    // 3. Auto 溢出悬停 / 拖拽与 AlwaysExpanded = 6px 粗滑块 + 半透明轨道胶囊。
    let mut hovered = ScrollBarDesc::vertical(viewport, 800.0, 120.0);
    hovered.hovered = true;
    let mut always = ScrollBarDesc::vertical(viewport, 800.0, 120.0);
    always.visibility = ScrollBarVisibility::AlwaysExpanded;
    for desc in [hovered, always] {
        let out = emit_scrollbar(600, &desc);
        assert_eq!(out.output.primitives.len(), 2);
        assert_eq!(out.output.primitives[0].size[0], SCROLLBAR_WIDTH);
        assert!(
            (out.output.primitives[0].opacity() - SCROLLBAR_TRACK_CAPSULE_OPACITY).abs() < 0.02
        );
        assert_eq!(out.output.primitives[1].size[0], SCROLLBAR_THUMB_WIDTH);
        assert!(out.output.primitives[1].opacity() > 0.99);
        assert_eq!(out.hits.len(), 2);
    }

    // 4. Hidden 即使溢出且悬停也始终 0 图元、0 命中区。
    let mut hidden = ScrollBarDesc::vertical(viewport, 800.0, 120.0);
    hidden.visibility = ScrollBarVisibility::Hidden;
    hidden.hovered = true;
    assert!(emit_scrollbar(600, &hidden).is_empty());
}

#[test]
fn dragging_thumb_under_dynamic_content_size_has_zero_drift_and_no_bottom_bounce() {
    let viewport = Rect::new(0.0, 0.0, 400.0, 300.0);
    let initial_desc = ScrollViewDesc::new(viewport, Vec2::new(400.0, 3000.0));
    let mut state = ScrollState::new();
    state.jump_to(&initial_desc, Vec2::new(0.0, 1500.0));
    let initial_track = initial_desc.track_rect(false);
    let initial_thumb = initial_desc.thumb_rect(state.offset(), false);

    // 在滑块内偏移 8px 处起拖（非中心抓点）。
    let grab_offset = 8.0_f32.min(initial_thumb.height() * 0.5);
    let start_pointer = initial_thumb.origin.y + grab_offset;
    state.begin_drag_with_desc(&initial_desc, ScrollbarAxis::Vertical, start_pointer);

    // 拖拽途中连续 200 次动态变更 content_size，验证中段不跳动、底端恒定 100% 无回弹。
    for step in 0..200_u32 {
        let content_h = match step % 4 {
            0 => 800.0 + f32::from((step % 17) as u16) * 40.0,
            1 => 50_000.0 + (step as f32) * 500.0,
            2 => 2_400.0 + (step as f32) * 15.0,
            _ => 300_000.0,
        };
        let dynamic_desc = ScrollViewDesc::new(viewport, Vec2::new(400.0, content_h));
        let track = dynamic_desc.track_rect(false);

        // 中段位置：滑块抓取点必须紧跟指针，不因历史 start_offset 产生漂移或跳动。
        let mid_pointer = track.origin.y + track.height() * 0.45;
        state.drag_to(&dynamic_desc, mid_pointer);
        let thumb_now = dynamic_desc.thumb_rect(state.offset(), false);
        let clamped_grab = grab_offset.clamp(0.0, thumb_now.height());
        let expected_top =
            (mid_pointer - clamped_grab).clamp(track.origin.y, track.max().y - thumb_now.height());
        assert!(
            (thumb_now.origin.y - expected_top).abs() < 0.25,
            "step={step} content_h={content_h}: thumb origin {} diverged from expected {expected_top}",
            thumb_now.origin.y
        );

        // 拖至轨道最底端：无论内容尺寸如何剧烈波动，均恒定收敛至 100% 最大偏移，无贴底回弹。
        state.drag_to(&dynamic_desc, track.max().y);
        assert!(
            (state.offset().y - dynamic_desc.max_offset().y).abs() < 1e-2,
            "step={step} content_h={content_h}: bottom drag bounced to {} != max {}",
            state.offset().y,
            dynamic_desc.max_offset().y
        );
    }

    // 经历 200 次内容尺寸突变后回拖至起点：必须精确回归 0.0，零累计漂移。
    let final_desc = ScrollViewDesc::new(viewport, Vec2::new(400.0, 12_000.0));
    state.drag_to(&final_desc, initial_track.origin.y + grab_offset);
    assert!(
        state.offset().y.abs() < 1e-2,
        "dragging back to start after 200 dynamic content changes drifted to {}",
        state.offset().y
    );
    state.end_drag();
}

#[test]
fn logical_scrollbar_survives_200_dynamic_changes_with_zero_drift_and_no_bottom_bounce() {
    use unbound_widgets::scroll::{LogicalScrollBarDesc, LogicalScrollbar};

    let mut bar = LogicalScrollbar::new(600.0, 30.0, 0.1).with_scroll_ratio(0.25);
    let initial_top = bar.thumb_top_px();
    let grab_offset = 9.0_f64;

    // 命中滑块内部：记录精确 grab_offset_in_thumb，不跳变当前比例。
    let ratio_on_press = bar.begin_drag(initial_top + grab_offset);
    assert!((ratio_on_press - 0.25).abs() < 1e-12);
    assert!(bar.is_dragging());

    // 连续 200 次动态变更 viewport_fraction（含触发 min_thumb_px 钳制）与 track_length_px。
    for step in 0..200_u32 {
        let track_len = 120.0 + f64::from((step * 37) % 1280);
        let viewport_frac = match step % 5 {
            0 => 1e-9,
            1 => 0.002 + f64::from(step) * 0.0005,
            2 => 0.35,
            3 => 0.78,
            _ => 0.01,
        };
        bar.set_metrics(track_len, viewport_frac);

        // 中段拖拽：滑块起点与期望位置精确一致（误差 < 1e-12）。
        let mid_pointer = track_len * 0.5;
        let _ = bar.drag_to(mid_pointer);
        let thumb_size = bar.thumb_size_px();
        let usable = bar.track_usable_px();
        let clamped_grab = grab_offset.clamp(0.0, thumb_size);
        let expected_top = (mid_pointer - clamped_grab).clamp(0.0, usable);
        assert!(
            (bar.thumb_top_px() - expected_top).abs() < 1e-12,
            "step={step}: thumb_top {} != expected {expected_top}",
            bar.thumb_top_px()
        );

        // 拖至轨道底端：恒定收敛至 1.0，无贴底回弹。
        let bottom_ratio = bar.drag_to(track_len);
        assert_eq!(bottom_ratio, 1.0, "step={step}: bottom drag must stay 1.0");
        assert_eq!(bar.scroll_ratio, 1.0);
    }

    // 200 次动态变更后回拖至起点：误差严格 < 1e-12，零累计漂移。
    bar.set_metrics(600.0, 0.05);
    let back_to_start = bar.drag_to(grab_offset);
    assert!(
        back_to_start.abs() < 1e-12,
        "dragging back to start drifted to {back_to_start}"
    );
    bar.end_drag();
    assert!(!bar.is_dragging());

    // 水平轴屏幕坐标指针映射同样遵循绝对轨道比例。
    let viewport = Rect::new(20.0, 40.0, 500.0, 200.0);
    let h_desc = LogicalScrollBarDesc::horizontal(viewport, 0.0, 0.05).with_min_thumb_px(30.0);
    let h_track = h_desc.track_rect();
    let h_thumb = h_desc.thumb_rect();
    let mut h_state = LogicalScrollbar::from_desc(&h_desc);
    let press = Vec2::new(h_thumb.origin.x + 10.0, h_thumb.center().y);
    let pressed_ratio = h_state
        .begin_drag_at(&h_desc, press)
        .expect("press on horizontal thumb must start drag");
    assert!(pressed_ratio.abs() < 1e-12);
    let end_ratio = h_state
        .drag_to_point(&h_desc, Vec2::new(h_track.max().x, h_track.center().y))
        .expect("dragging horizontal thumb must yield ratio");
    assert_eq!(end_ratio, 1.0);
}

#[test]
fn logical_scrollbar_track_click_centers_thumb_and_jumps_immediately() {
    use unbound_widgets::scroll::{LogicalScrollBarDesc, LogicalScrollbar};

    let mut bar = LogicalScrollbar::new(400.0, 40.0, 0.1);
    // 滑块位于 [0.0, 40.0]，点击轨道空白处 pointer = 220.0 应居中抓取并立即跳转。
    let jumped = bar.begin_drag(220.0);
    let expected = (220.0 - 20.0) / 360.0;
    assert!((jumped - expected).abs() < 1e-12);
    assert!((bar.scroll_ratio - expected).abs() < 1e-12);
    assert!(bar.is_dragging());

    // 继续拖拽时保持居中抓取点，拖至底端精确到 1.0。
    assert_eq!(bar.drag_to(400.0), 1.0);
    bar.end_drag();

    // 通过描述符的屏幕坐标接口在垂直与水平双轴验证空白轨道点击居中跳转。
    let viewport = Rect::new(10.0, 20.0, 300.0, 200.0);
    let v_desc = LogicalScrollBarDesc::vertical(viewport, 0.0, 0.2).with_min_thumb_px(30.0);
    let v_track = v_desc.track_rect();
    let click_mid = Vec2::new(v_track.center().x, v_track.center().y);
    let v_ratio = v_desc
        .jump_ratio_for_track_click(click_mid)
        .expect("vertical track click outside thumb must jump");
    assert!((v_ratio - 0.5).abs() < 1e-6);

    let h_desc = LogicalScrollBarDesc::horizontal(viewport, 0.0, 0.2).with_min_thumb_px(30.0);
    let h_track = h_desc.track_rect();
    let h_mid = Vec2::new(h_track.center().x, h_track.center().y);
    let h_ratio = h_desc
        .jump_ratio_for_track_click(h_mid)
        .expect("horizontal track click outside thumb must jump");
    assert!((h_ratio - 0.5).abs() < 1e-6);
}

#[test]
fn logical_scrollbar_handles_non_finite_out_of_bounds_and_degenerate_tracks() {
    use unbound_widgets::scroll::LogicalScrollbar;

    // 1. 非有限值与越界输入均安全钳制，绝不产生 NaN。
    let mut bad = LogicalScrollbar::new(f64::NAN, f64::NAN, f64::NAN);
    assert_eq!(bad.track_length_px, 0.0);
    assert_eq!(bad.thumb_size_px(), 0.0);
    assert_eq!(bad.track_usable_px(), 0.0);
    assert_eq!(bad.drag_to(f64::NAN), 0.0);
    assert_eq!(bad.drag_to(f64::INFINITY), 0.0);

    bad.set_metrics(500.0, -0.5);
    assert_eq!(bad.viewport_fraction, 0.0);
    assert!((bad.thumb_size_px() - 30.0).abs() < 1e-12);
    bad.set_scroll_ratio(1.5);
    assert_eq!(bad.scroll_ratio, 1.0);
    bad.set_scroll_ratio(-0.2);
    assert_eq!(bad.scroll_ratio, 0.0);
    assert_eq!(bad.drag_to(f64::INFINITY), 1.0);
    assert_eq!(bad.drag_to(f64::NEG_INFINITY), 0.0);
    let before_nan = bad.scroll_ratio;
    assert_eq!(bad.drag_to(f64::NAN), before_nan);

    // 2. track_usable <= 0.0 退化情形（min_thumb_px >= track_length_px 或 viewport_fraction >= 1.0）。
    let mut degenerate = LogicalScrollbar::new(24.0, 30.0, 0.05);
    assert_eq!(degenerate.thumb_size_px(), 24.0);
    assert_eq!(degenerate.track_usable_px(), 0.0);
    assert_eq!(degenerate.begin_drag(12.0), 0.0);
    assert_eq!(degenerate.drag_to(24.0), 0.0);

    let mut no_overflow = LogicalScrollbar::new(400.0, 30.0, 1.2);
    assert!(!no_overflow.is_overflowing());
    assert_eq!(no_overflow.track_usable_px(), 0.0);
    assert_eq!(no_overflow.drag_to(200.0), 0.0);

    // 3. f64 高精度边界保留（f32 会在此处坍缩丢失精度）。
    let mut hi_prec = LogicalScrollbar::new(1000.0, 30.0, 1e-9);
    let near_zero = 1e-12_f64;
    hi_prec.set_scroll_ratio(near_zero);
    assert_eq!(hi_prec.scroll_ratio, near_zero);
    let near_one = 1.0_f64 - 1e-12;
    hi_prec.set_scroll_ratio(near_one);
    assert_eq!(hi_prec.scroll_ratio, near_one);
    assert!(hi_prec.scroll_ratio < 1.0);
}

#[test]
fn logical_scrollbar_emitter_reuses_win11_visual_and_hit_contract_on_both_axes() {
    use unbound_widgets::scroll::{LogicalScrollBarDesc, emit_logical_scrollbar};

    let viewport = Rect::new(0.0, 0.0, 320.0, 240.0);

    // 未溢出（viewport_fraction >= 1.0）= 0 图元、0 命中区。
    let fit = LogicalScrollBarDesc::vertical(viewport, 0.0, 1.0);
    assert!(emit_logical_scrollbar(800, &fit).is_empty());

    // Hidden 模式 = 0 图元、0 命中区。
    let mut hidden = LogicalScrollBarDesc::vertical(viewport, 0.5, 0.1);
    hidden.visibility = ScrollBarVisibility::Hidden;
    hidden.hovered = true;
    assert!(emit_logical_scrollbar(800, &hidden).is_empty());

    // Auto 静止态：固定 2 图元槽位（透明轨道胶囊 + 2px 细指示条）+ 2 命中区 + 遵循 min_thumb_px。
    let v_idle_desc = LogicalScrollBarDesc::vertical(viewport, 0.5, 1e-6).with_min_thumb_px(36.0);
    let v_idle = emit_logical_scrollbar(800, &v_idle_desc);
    assert_eq!(v_idle.output.primitives.len(), 2);
    assert_eq!(v_idle.output.primitives[0].opacity(), 0.0);
    assert_eq!(
        v_idle.output.primitives[1].size[0],
        SCROLLBAR_THUMB_IDLE_WIDTH
    );
    assert!((v_idle.output.primitives[1].opacity() - SCROLLBAR_IDLE_OPACITY).abs() < 0.02);
    assert_eq!(v_idle.hits.len(), 2);
    assert_eq!(
        v_idle.thumb_node,
        Some(scrollbar_thumb_node(800, ScrollbarAxis::Vertical))
    );
    assert_eq!(
        v_idle.track_node,
        Some(scrollbar_track_node(800, ScrollbarAxis::Vertical))
    );
    let v_thumb = v_idle.thumb_rect.expect("vertical logical thumb rect");
    assert!((v_thumb.height() - 36.0).abs() < 1e-3);

    // 悬停/展开态在水平轴上呈现 6px 粗滑块与半透明轨道胶囊。
    let mut h_exp_desc =
        LogicalScrollBarDesc::horizontal(viewport, 0.25, 0.1).with_min_thumb_px(30.0);
    h_exp_desc.hovered = true;
    let h_exp = emit_logical_scrollbar(801, &h_exp_desc);
    assert_eq!(h_exp.output.primitives.len(), 2);
    assert_eq!(h_exp.output.primitives[0].size[1], SCROLLBAR_WIDTH);
    assert!((h_exp.output.primitives[0].opacity() - SCROLLBAR_TRACK_CAPSULE_OPACITY).abs() < 0.02);
    assert_eq!(h_exp.output.primitives[1].size[1], SCROLLBAR_THUMB_WIDTH);
    assert!(h_exp.output.primitives[1].opacity() > 0.99);
    assert_eq!(
        h_exp.thumb_node,
        Some(scrollbar_thumb_node(801, ScrollbarAxis::Horizontal))
    );
    assert_eq!(
        h_exp.track_node,
        Some(scrollbar_track_node(801, ScrollbarAxis::Horizontal))
    );
}
