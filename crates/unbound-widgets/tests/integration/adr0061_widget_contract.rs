//! ADR-0061 控件层外部行为契约集成测试（工单 #515 / #516 / #517）。
//!
//! 严格从外部契约、几何不变量与边界破坏输入出发，验证：
//! - #515：`Draw2dCommand::SolidRectRgba` 与 `Draw2dCommand::ExternalImage` 批量发射、零透明跳过与异常参数钳制；
//! - #516：`ScrollBarStyle` 人机厚度（14/4/10）、静止/展开态厚度对比、`Hidden` 策略与轨道点击拦截；
//! - #517：`place_submenu_rect` 右展开/左翻转/视口钳制、`measure_menu_width` 宽度边界与 `submenu_panel_node` 确定性唯一键。

use std::collections::HashSet;

use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType, pack_rgba8};
use unbound_math::{Rect, Vec2, f16_to_f32};
use unbound_widgets::menu::{MenuItem, measure_menu_width, place_submenu_rect, submenu_panel_node};
use unbound_widgets::scroll::{
    ScrollBarDesc, ScrollBarStyle, ScrollBarVisibility, ScrollPointerEvent, ScrollState,
    ScrollableArea, ScrollbarAxis, emit_scrollbar, scrollbar_thumb_node, scrollbar_track_node,
};
use unbound_widgets::{Draw2dCommand, emit_draw_list};

#[test]
fn solid_rect_rgba_batch_1500_emits_exact_count_and_skips_zero_alpha_and_degenerate() {
    let bounds = Rect::new(24.0, 48.0, 1200.0, 800.0);
    let mut commands = Vec::with_capacity(1506);

    // 构造 1500 条合法的实心 RGBA8 矩形命令，覆盖全不透明与半透明样本。
    for idx in 0..1500usize {
        let col = (idx % 50) as f32;
        let row = (idx / 50) as f32;
        let rect = Rect::new(col * 20.0, row * 20.0, 16.0, 14.0);
        let alpha = if idx % 3 == 0 { 255 } else { 180 };
        let rgba = [(idx % 256) as u8, ((idx * 7) % 256) as u8, 96, alpha];
        let radius = (idx % 5) as f32;
        commands.push(Draw2dCommand::solid_rect_rgba(rect, rgba, radius));
    }

    // 混入零透明与退化尺寸边界命令，验证它们不会污染输出图元列表。
    commands.push(Draw2dCommand::solid_rect_rgba(
        Rect::new(0.0, 0.0, 40.0, 40.0),
        [255, 0, 0, 0],
        4.0,
    ));
    commands.push(Draw2dCommand::solid_rect_rgba(
        Rect::new(10.0, 10.0, 0.0, 40.0),
        [0, 255, 0, 255],
        2.0,
    ));
    commands.push(Draw2dCommand::solid_rect_rgba(
        Rect::new(10.0, 10.0, 40.0, -5.0),
        [0, 0, 255, 255],
        2.0,
    ));

    let output = emit_draw_list(bounds, &commands, 120, true);
    assert_eq!(
        output.primitives.len(),
        1500,
        "1500 valid SolidRectRgba commands must emit exactly 1500 primitives while skipping zero-alpha and degenerate rects"
    );
    assert_eq!(
        output.clips.len(),
        1,
        "clipped draw list must push a single shared AABB clip node"
    );

    // 校验所有图元共享裁剪节点、使用直接 RGBA 通道并具有正尺寸与有效世界偏移。
    for prim in &output.primitives {
        let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
        assert_eq!(ty, PrimType::RoundedRect);
        assert_ne!(flags & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
        assert_eq!(prim.clip_idx, 0);
        assert!(prim.size[0] > 0.0 && prim.size[1] > 0.0);
        assert!(prim.local_pos[0] >= bounds.origin.x);
        assert!(prim.local_pos[1] >= bounds.origin.y);
    }

    // 抽检首尾图元的打包颜色与坐标平移不变量。
    let first = &output.primitives[0];
    assert_eq!(first.local_pos, [bounds.origin.x, bounds.origin.y]);
    assert_eq!(first.fill_token_or_uv, pack_rgba8([0, 0, 96, 255]));

    let last = &output.primitives[1499];
    assert_eq!(
        last.local_pos,
        [bounds.origin.x + 49.0 * 20.0, bounds.origin.y + 29.0 * 20.0]
    );
    assert_eq!(
        last.fill_token_or_uv,
        pack_rgba8([(1499 % 256) as u8, ((1499 * 7) % 256) as u8, 96, 180])
    );
}

#[test]
fn solid_rect_rgba_clamps_negative_nan_and_infinite_radii() {
    let bounds = Rect::new(0.0, 0.0, 400.0, 200.0);
    let commands = vec![
        Draw2dCommand::solid_rect_rgba(Rect::new(0.0, 0.0, 40.0, 40.0), [200, 100, 50, 255], -12.0),
        Draw2dCommand::solid_rect_rgba(
            Rect::new(50.0, 0.0, 40.0, 40.0),
            [200, 100, 50, 255],
            f32::NAN,
        ),
        Draw2dCommand::solid_rect_rgba(
            Rect::new(100.0, 0.0, 40.0, 40.0),
            [200, 100, 50, 255],
            f32::INFINITY,
        ),
        Draw2dCommand::solid_rect_rgba(
            Rect::new(150.0, 0.0, 40.0, 40.0),
            [200, 100, 50, 255],
            f32::NEG_INFINITY,
        ),
        Draw2dCommand::solid_rect_rgba(Rect::new(200.0, 0.0, 40.0, 40.0), [200, 100, 50, 255], 6.0),
    ];

    let output = emit_draw_list(bounds, &commands, 10, false);
    assert_eq!(output.primitives.len(), 5);

    // 前四个异常圆角（负数、NaN、正/负无穷）必须安全钳制为 0.0。
    for (idx, prim) in output.primitives.iter().enumerate().take(4) {
        for raw_r in prim.corner_radii {
            let r = f16_to_f32(raw_r);
            assert!(r.is_finite(), "corner radius must be finite");
            assert_eq!(r, 0.0, "invalid radius at index {idx} must clamp to 0.0");
        }
    }

    // 正常正圆角必须保留（允许 f16 量化误差）。
    for raw_r in output.primitives[4].corner_radii {
        let r = f16_to_f32(raw_r);
        assert!(
            (r - 6.0).abs() < 0.05,
            "valid positive radius must be preserved, got {r}"
        );
    }
}

#[test]
fn external_image_clamps_uv_opacity_and_radius_and_skips_invalid_entries() {
    let bounds = Rect::new(10.0, 20.0, 600.0, 400.0);
    let commands = vec![
        // 0: 合法标准命令
        Draw2dCommand::external_image(
            Rect::new(0.0, 0.0, 100.0, 80.0),
            7,
            [0.25, 0.1, 0.75, 0.9],
            8.0,
            0.6,
        ),
        // 1: 越界 UV + 超上限透明度 + 负圆角
        Draw2dCommand::external_image(
            Rect::new(120.0, 0.0, 100.0, 80.0),
            9,
            [-0.5, -1.0, 1.8, 2.5],
            -4.0,
            2.5,
        ),
        // 2: 倒置 UV（u_max < u_min, v_max < v_min）+ NaN 圆角
        Draw2dCommand::external_image(
            Rect::new(240.0, 0.0, 100.0, 80.0),
            11,
            [0.8, 0.7, 0.2, 0.1],
            f32::NAN,
            0.5,
        ),
        // 3: 含 NaN 的 UV（应回退到合法有限单位区间）
        Draw2dCommand::external_image(
            Rect::new(360.0, 0.0, 100.0, 80.0),
            13,
            [f32::NAN, 0.0, 1.0, f32::INFINITY],
            4.0,
            1.0,
        ),
        // 以下均为非法跳过项：零透明、负透明、NaN 透明、退化尺寸、越界句柄
        Draw2dCommand::external_image(
            Rect::new(0.0, 100.0, 50.0, 50.0),
            15,
            [0.0, 0.0, 1.0, 1.0],
            0.0,
            0.0,
        ),
        Draw2dCommand::external_image(
            Rect::new(60.0, 100.0, 50.0, 50.0),
            16,
            [0.0, 0.0, 1.0, 1.0],
            0.0,
            -0.25,
        ),
        Draw2dCommand::external_image(
            Rect::new(120.0, 100.0, 50.0, 50.0),
            17,
            [0.0, 0.0, 1.0, 1.0],
            0.0,
            f32::NAN,
        ),
        Draw2dCommand::external_image(
            Rect::new(180.0, 100.0, 0.0, 50.0),
            18,
            [0.0, 0.0, 1.0, 1.0],
            0.0,
            1.0,
        ),
        Draw2dCommand::external_image(
            Rect::new(240.0, 100.0, 50.0, 50.0),
            u64::MAX,
            [0.0, 0.0, 1.0, 1.0],
            0.0,
            1.0,
        ),
    ];

    let output = emit_draw_list(bounds, &commands, 50, true);
    assert_eq!(
        output.primitives.len(),
        4,
        "only the 4 valid ExternalImage commands must emit primitives"
    );
    assert_eq!(output.payloads.len(), 4);

    // 校验图元 0：正常 UV、纹理槽位、透明度与正圆角。
    let p0 = &output.primitives[0];
    assert_eq!(p0.prim_type(), PrimType::Image);
    assert_eq!(p0.border_token_or_tex, 7);
    assert!((p0.opacity() - 0.6).abs() < 0.01);
    assert!((f16_to_f32(p0.corner_radii[0]) - 8.0).abs() < 0.05);
    let pay0 = &output.payloads[p0.extra_payload_idx as usize];
    assert!((pay0.p0[0] - 0.25).abs() < 1e-5 && (pay0.p0[1] - 0.1).abs() < 1e-5);
    assert!((pay0.p1[0] - 0.75).abs() < 1e-5 && (pay0.p1[1] - 0.9).abs() < 1e-5);

    // 校验图元 1：越界 UV 钳制到 [0, 1]，超上限透明度钳制到 1.0，负圆角钳制为 0.0。
    let p1 = &output.primitives[1];
    assert_eq!(p1.border_token_or_tex, 9);
    assert!((p1.opacity() - 1.0).abs() < 1e-4);
    assert_eq!(f16_to_f32(p1.corner_radii[0]), 0.0);
    let pay1 = &output.payloads[p1.extra_payload_idx as usize];
    assert_eq!(pay1.p0, [0.0, 0.0]);
    assert_eq!(pay1.p1, [1.0, 1.0]);

    // 校验图元 2：倒置 UV 保持非退化单调顺序（max >= min）且圆角非负有限。
    let p2 = &output.primitives[2];
    let pay2 = &output.payloads[p2.extra_payload_idx as usize];
    assert!(pay2.p0[0] >= 0.0 && pay2.p1[0] <= 1.0 && pay2.p1[0] >= pay2.p0[0]);
    assert!(pay2.p0[1] >= 0.0 && pay2.p1[1] <= 1.0 && pay2.p1[1] >= pay2.p0[1]);
    assert_eq!(f16_to_f32(p2.corner_radii[0]), 0.0);

    // 校验图元 3：含 NaN / 无穷的 UV 必须回退到有限 [0, 1] 区间。
    let p3 = &output.primitives[3];
    let pay3 = &output.payloads[p3.extra_payload_idx as usize];
    for v in [pay3.p0[0], pay3.p0[1], pay3.p1[0], pay3.p1[1]] {
        assert!(
            v.is_finite() && (0.0..=1.0).contains(&v),
            "fallback UV must be finite in [0, 1], got {v}"
        );
    }
    assert!(pay3.p1[0] >= pay3.p0[0] && pay3.p1[1] >= pay3.p0[1]);
}

#[test]
fn scrollbar_style_custom_14_4_10_geometry_and_idle_vs_expanded_thickness() {
    let custom_style = ScrollBarStyle::new()
        .with_hit_width(14.0)
        .with_idle_thumb_thickness(4.0)
        .with_expanded_thumb_thickness(10.0)
        .with_intercept_track_click(true);

    let viewport = Rect::new(20.0, 30.0, 320.0, 200.0);
    let owner = 0x5160_0001;

    // 垂直滚动条：静止态（4px）与悬停展开态（10px），热区宽度均为 14px。
    let mut idle_v = ScrollBarDesc::vertical(viewport, 1200.0, 120.0).with_style(custom_style);
    idle_v.hovered = false;
    idle_v.dragging = false;
    let out_idle_v = emit_scrollbar(owner, &idle_v);

    let track_v = out_idle_v
        .track_rect
        .expect("overflowing vertical scrollbar must expose track_rect");
    let thumb_hit_v = out_idle_v
        .thumb_rect
        .expect("overflowing vertical scrollbar must expose thumb_rect");
    let visible_idle_v = out_idle_v
        .visible_thumb_rect
        .expect("overflowing vertical scrollbar must expose visible_thumb_rect");

    assert!((track_v.width() - 14.0).abs() < 1e-3);
    assert!((thumb_hit_v.width() - 14.0).abs() < 1e-3);
    assert!((visible_idle_v.width() - 4.0).abs() < 1e-3);
    assert!(viewport.contains_rect(&track_v));
    assert!(track_v.contains_rect(&thumb_hit_v));
    assert!(
        out_idle_v
            .hits
            .iter()
            .any(|h| h.node == scrollbar_track_node(owner, ScrollbarAxis::Vertical))
    );
    assert!(
        out_idle_v
            .hits
            .iter()
            .any(|h| h.node == scrollbar_thumb_node(owner, ScrollbarAxis::Vertical))
    );

    let mut hovered_v = idle_v.clone();
    hovered_v.hovered = true;
    let out_hovered_v = emit_scrollbar(owner, &hovered_v);
    let visible_expanded_v = out_hovered_v
        .visible_thumb_rect
        .expect("hovered vertical scrollbar must expose visible_thumb_rect");

    assert!((visible_expanded_v.width() - 10.0).abs() < 1e-3);
    assert!(
        visible_expanded_v.width() > visible_idle_v.width(),
        "expanded thumb ({}) must be strictly thicker than idle thumb ({})",
        visible_expanded_v.width(),
        visible_idle_v.width()
    );

    // 水平滚动条对称验证：热区高度 14px，静止 4px -> 展开 10px。
    let mut idle_h = ScrollBarDesc::horizontal(viewport, 1200.0, 80.0).with_style(custom_style);
    let out_idle_h = emit_scrollbar(owner, &idle_h);
    idle_h.visibility = ScrollBarVisibility::AlwaysExpanded;
    let out_always_h = emit_scrollbar(owner, &idle_h);

    assert!((out_idle_h.track_rect.expect("h track").height() - 14.0).abs() < 1e-3);
    assert!((out_idle_h.visible_thumb_rect.expect("h idle").height() - 4.0).abs() < 1e-3);
    assert!(
        (out_always_h
            .visible_thumb_rect
            .expect("h expanded")
            .height()
            - 10.0)
            .abs()
            < 1e-3
    );

    // Hidden 策略：即使内容严重溢出也必须完全不发射任何图元与命中区。
    let mut hidden_v = idle_v;
    hidden_v.visibility = ScrollBarVisibility::Hidden;
    let out_hidden = emit_scrollbar(owner, &hidden_v);
    assert!(out_hidden.is_empty());
    assert!(out_hidden.track_rect.is_none());
    assert!(out_hidden.thumb_rect.is_none());
    assert!(out_hidden.visible_thumb_rect.is_none());
}

#[test]
fn scrollbar_intercept_track_click_blocks_paging_while_preserving_thumb_drag() {
    let viewport = Rect::new(0.0, 0.0, 300.0, 200.0);
    let style_intercept = ScrollBarStyle::new()
        .with_hit_width(14.0)
        .with_idle_thumb_thickness(4.0)
        .with_expanded_thumb_thickness(10.0)
        .with_intercept_track_click(true);
    let style_default = style_intercept.with_intercept_track_click(false);

    let area_intercept = ScrollableArea::vertical(
        0x5160_0002,
        viewport,
        1000.0,
        unbound_widgets::ScrollPersistence::Ephemeral,
    )
    .with_scrollbar_style(style_intercept);
    let area_default = ScrollableArea::vertical(
        0x5160_0003,
        viewport,
        1000.0,
        unbound_widgets::ScrollPersistence::Ephemeral,
    )
    .with_scrollbar_style(style_default);

    let desc_intercept = area_intercept.to_scroll_view_desc();
    let desc_default = area_default.to_scroll_view_desc();

    let track = desc_intercept.track_rect(false);
    let thumb = desc_intercept.thumb_rect(Vec2::ZERO, false);
    assert!((track.width() - 14.0).abs() < 1e-3);

    // 选取滑块下方明确的空白滑道点击点。
    let blank_track_pos = Vec2::new(
        track.origin.x + track.width() * 0.5,
        (thumb.max().y + track.max().y) * 0.5,
    );
    assert!(track.contains_point(blank_track_pos));
    assert!(!thumb.contains_point(blank_track_pos));

    // 对照组：intercept_track_click = false 时空白滑道点击应执行内部翻页。
    let mut state_default = ScrollState::new();
    let default_changed =
        state_default.reduce_pointer(&desc_default, ScrollPointerEvent::Press(blank_track_pos));
    assert!(
        default_changed,
        "default scrollbar must page when blank track is clicked"
    );
    state_default.step_with_policy(&desc_default, 1.0, unbound_anim::MotionPolicy::normal());
    assert!(
        state_default.offset().y > 0.0,
        "default scrollbar offset must advance after blank track click"
    );

    // 拦截组：intercept_track_click = true 时空白滑道点击不得触发内部翻页。
    let mut state_intercept = ScrollState::new();
    let intercept_changed =
        state_intercept.reduce_pointer(&desc_intercept, ScrollPointerEvent::Press(blank_track_pos));
    assert!(
        !intercept_changed,
        "intercept_track_click = true must not trigger internal paging on blank track click"
    );
    assert_eq!(state_intercept.dragging(), None);
    state_intercept.step_with_policy(&desc_intercept, 1.0, unbound_anim::MotionPolicy::normal());
    assert_eq!(
        state_intercept.offset().y,
        0.0,
        "offset must remain unchanged after intercepted blank track click"
    );

    // 同一拦截配置下，直接拖拽滑块仍须正常工作。
    let thumb_center = Vec2::new(
        thumb.origin.x + thumb.width() * 0.5,
        thumb.origin.y + thumb.height() * 0.5,
    );
    assert!(
        state_intercept.reduce_pointer(&desc_intercept, ScrollPointerEvent::Press(thumb_center),)
    );
    assert_eq!(state_intercept.dragging(), Some(ScrollbarAxis::Vertical));

    assert!(state_intercept.reduce_pointer(
        &desc_intercept,
        ScrollPointerEvent::Drag(Vec2::new(thumb_center.x, thumb_center.y + 60.0)),
    ));
    assert!(
        state_intercept.offset().y > 0.0,
        "native thumb drag must still scroll when intercept_track_click is enabled"
    );

    assert!(state_intercept.reduce_pointer(&desc_intercept, ScrollPointerEvent::Release));
    assert_eq!(state_intercept.dragging(), None);
}

#[test]
fn place_submenu_rect_handles_right_expansion_left_flip_and_viewport_clamping() {
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let submenu_size = Vec2::new(160.0, 140.0);

    // 右侧空间充足：子菜单展开于父项右侧且留在视口内。
    let parent_left = Rect::new(100.0, 120.0, 180.0, 32.0);
    let right_placed = place_submenu_rect(parent_left, submenu_size, viewport);
    assert!(
        right_placed.origin.x >= parent_left.max().x - 1e-3,
        "submenu must expand to the right when space allows: {right_placed:?}"
    );
    assert!(viewport.contains_rect(&right_placed));

    // 右侧贴边越界：自动向左翻转至父项左侧且不越出视口。
    let parent_right_edge = Rect::new(660.0, 120.0, 130.0, 32.0);
    let flipped_left = place_submenu_rect(parent_right_edge, submenu_size, viewport);
    assert!(
        flipped_left.max().x <= parent_right_edge.origin.x + 1e-3,
        "submenu must flip to the left of parent when right side overflows: {flipped_left:?}"
    );
    assert!(viewport.contains_rect(&flipped_left));

    // 底部越界：垂直方向必须向上钳制在视口底边以内。
    let parent_bottom = Rect::new(120.0, 550.0, 180.0, 32.0);
    let bottom_clamped = place_submenu_rect(parent_bottom, Vec2::new(160.0, 240.0), viewport);
    assert!(bottom_clamped.origin.y >= viewport.origin.y);
    assert!(bottom_clamped.max().y <= viewport.max().y);
    assert!(viewport.contains_rect(&bottom_clamped));

    // 顶部边界与超大尺寸子菜单：不得越出视口四边。
    let parent_top = Rect::new(120.0, 0.0, 180.0, 32.0);
    let top_clamped = place_submenu_rect(parent_top, Vec2::new(160.0, 120.0), viewport);
    assert!(top_clamped.origin.y >= viewport.origin.y);
    assert!(viewport.contains_rect(&top_clamped));

    let oversized = place_submenu_rect(parent_left, Vec2::new(1200.0, 900.0), viewport);
    assert!(viewport.contains_rect(&oversized));
    assert!(oversized.width() <= viewport.width());
    assert!(oversized.height() <= viewport.height());
}

#[test]
fn measure_menu_width_clamps_bounds_and_submenu_panel_node_is_deterministic_unique() {
    // 宽度钳制：极短项与纯分隔线钳制到 min_width，超长标签钳制到 max_width。
    let short_items = vec![MenuItem::action("OK")];
    let sep_only = vec![MenuItem::separator()];
    let long_items = vec![MenuItem::action(
        "Extremely Long Menu Action Label That Should Clamp To Maximum Allowed Width",
    )];
    let plain_mid = vec![MenuItem::action("Transform")];
    let submenu_mid =
        vec![MenuItem::action("Transform").with_submenu(vec![MenuItem::action("Rotate")])];

    let w_short = measure_menu_width(&short_items, 140.0, 320.0);
    let w_sep = measure_menu_width(&sep_only, 140.0, 320.0);
    let w_long = measure_menu_width(&long_items, 140.0, 320.0);
    let w_plain = measure_menu_width(&plain_mid, 80.0, 320.0);
    let w_sub = measure_menu_width(&submenu_mid, 80.0, 320.0);

    assert!((w_short - 140.0).abs() < 1e-3);
    assert!((w_sep - 140.0).abs() < 1e-3);
    assert!((w_long - 320.0).abs() < 1e-3);
    assert!(
        w_sub >= w_plain,
        "submenu indicator must not shrink measured width (plain={w_plain}, sub={w_sub})"
    );
    assert!((80.0..=320.0).contains(&w_sub));

    // 子菜单面板节点键：空路径返回根键，非空路径具备确定性与跨路径/跨菜单唯一性。
    let menu_a = 0x5170_0001;
    let menu_b = 0x5170_0002;
    assert_eq!(submenu_panel_node(menu_a, &[]), menu_a);
    assert_eq!(
        submenu_panel_node(menu_a, &[1, 2]),
        submenu_panel_node(menu_a, &[1, 2])
    );

    let paths: &[&[usize]] = &[
        &[0],
        &[1],
        &[0, 0],
        &[0, 1],
        &[1, 0],
        &[0, 1, 2],
        &[2, 1, 0],
    ];
    let mut keys = HashSet::new();
    keys.insert(menu_a);
    for path in paths {
        let key = submenu_panel_node(menu_a, path);
        assert!(
            keys.insert(key),
            "submenu_panel_node collided for menu_a path {path:?}"
        );
    }
    assert_ne!(
        submenu_panel_node(menu_a, &[0, 1]),
        submenu_panel_node(menu_b, &[0, 1]),
        "different root menu keys must not collide for the same submenu path"
    );
}
