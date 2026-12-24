//! 核心交互组件边界安全（非有限浮点、UTF-8 边界、大索引防溢出、零 panic）与热路径行为回归测试。

use unbound_abi::Edges;
use unbound_math::{Color, Rect, Vec2};
use unbound_widgets::curve_editor::{
    CurveEditorState, CurveHandle, GradientEditorState, GradientStop,
};
use unbound_widgets::masonry::{AspectRatioBoxDesc, MasonryDesc, MasonryItem, layout_masonry};
use unbound_widgets::overlay::{PopupPlacement, place_adaptive_popup, place_combo_popup};
use unbound_widgets::scroll::{ScrollBarDesc, ScrollPointerEvent};
use unbound_widgets::slider::{SliderDesc, SliderKey, reduce_slider_key, value_from_pointer};
use unbound_widgets::table::ColumnSpec;
use unbound_widgets::text_area::{TextAreaDesc, TextAreaState, logical_lines};
use unbound_widgets::text_input::TextEditState;
use unbound_widgets::tree_table::TreeTableState;
use unbound_widgets::virtual_grid::{GridColumnSizing, VirtualGridDesc};
use unbound_widgets::virtual_views::{FixedVirtualList, VariableVirtualList};

#[test]
fn text_input_utf8_max_bytes_undo_cap_and_non_finite_scroll() {
    let mut state = TextEditState::new();
    // 4 字节 Emoji 序列在 7 字节预算下只能写入 1 个完整码点，不得拆分 UTF-8。
    state.insert("🚀🔥✨", 7);
    assert_eq!(state.text(), "🚀");
    assert_eq!(state.cursor(), 4);

    // 2 字节希腊字母混合插入后，继续截断仍保持合法边界。
    state.insert("αβγ", 7);
    assert_eq!(state.text(), "🚀α");
    assert_eq!(state.cursor(), 6);

    // 非有限光标与视口宽度不得污染横向滚动偏移。
    state.ensure_caret_visible(120.0, 50.0);
    let before = state.scroll_x();
    state.ensure_caret_visible(f32::NAN, 50.0);
    assert_eq!(state.scroll_x(), before);
    state.ensure_caret_visible(f32::INFINITY, f32::NAN);
    assert_eq!(state.scroll_x(), before);

    // 连续非合并写入超过 256 步后，撤销栈应平滑截断至 256 步且无 O(N) 异常。
    let mut undo_state = TextEditState::new();
    for step in 0..300usize {
        undo_state.insert(&format!("{step}x"), usize::MAX);
        // `backspace` 显式打断键入合并，确保每轮产生独立撤销快照。
        undo_state.backspace();
    }
    let mut undone = 0usize;
    while undo_state.undo() {
        undone += 1;
    }
    assert_eq!(undone, 256);
}

#[test]
fn text_area_non_finite_height_and_line_count_parity() {
    let desc = TextAreaDesc::new(Rect::new(0.0, 0.0, 300.0, 120.0));
    let mut state = TextAreaState::new();
    state.edit.insert("line1\n🚀line2\nline3", usize::MAX);

    let lines = logical_lines(state.edit.text());
    assert_eq!(lines.len(), 3);
    assert!(
        (state.effective_content_height(&desc) - 3.0 * desc.effective_line_height()).abs()
            < f32::EPSILON
    );

    // 非有限外部内容高度应被安全清洗，不得产生 NaN 或 Inf。
    state.set_content_height(f32::NAN);
    assert!(state.effective_content_height(&desc).is_finite());
    state.set_content_height(f32::INFINITY);
    assert!(state.effective_content_height(&desc).is_finite());

    let handled = state.reduce_scrollbar_pointer(
        &desc,
        f32::INFINITY,
        ScrollPointerEvent::Press(Vec2::new(295.0, 10.0)),
    );
    assert!(!handled);
    assert!(state.effective_content_height(&desc).is_finite());
}

#[test]
fn virtual_views_non_finite_geometry_overscan_and_fenwick_parity() {
    let fixed = FixedVirtualList::new(1_000_000, f32::NAN)
        .with_gap(f32::INFINITY)
        .with_padding(Edges {
            left: f32::NAN,
            top: f32::INFINITY,
            right: -10.0,
            bottom: f32::NEG_INFINITY,
        });
    assert!(fixed.total_height_f64().is_finite());
    let range = fixed.visible_range(0.0, 200.0, usize::MAX);
    assert_eq!(range, 0..1_000_000);
    let scroll = fixed.scroll_offset_for_index(usize::MAX, 200.0);
    assert!(scroll.is_finite());

    // 可变高度列表应清洗 NaN/Inf，并验证 O(N) Fenwick 建树与逐项前缀和一致。
    let heights = vec![20.0, f32::NAN, 35.0, f32::INFINITY, 18.0, -5.0, 42.0, 11.0];
    let mut var = VariableVirtualList::from_heights(heights);
    let expected = [20.0_f64, 1.0, 35.0, 1.0, 18.0, 1.0, 42.0, 11.0];
    let mut prefix = 0.0_f64;
    for (idx, &h) in expected.iter().enumerate() {
        assert!((var.offset_of_f64(idx) - prefix).abs() < 1e-6);
        prefix += h;
    }
    assert!((var.total_height_f64() - prefix).abs() < 1e-6);

    var.resize(12, f32::INFINITY);
    assert_eq!(var.len(), 12);
    assert!((var.total_height_f64() - (prefix + 4.0)).abs() < 1e-6);

    let win = var.window(f32::NAN, 100.0, usize::MAX);
    assert!(win.offset.is_finite());
    assert_eq!(win.first, 0);
    assert_eq!(win.last, 12);
}

#[test]
fn virtual_grid_non_finite_and_large_item_count_safety() {
    let mut desc = VirtualGridDesc::new(Rect::new(0.0, 0.0, 400.0, 300.0), 1_000)
        .with_row_height(f32::INFINITY)
        .with_gaps(f32::NAN, f32::INFINITY)
        .with_overscan_rows(usize::MAX);
    desc.column_sizing = GridColumnSizing::MinWidth(f32::NAN);

    let (cols, cell_w) = desc.layout_columns();
    assert!(cols >= 1);
    assert!(cell_w.is_finite() && cell_w >= 16.0);
    assert!(desc.total_height().is_finite());
    assert!(desc.max_scroll_y().is_finite());

    let win = desc.window(f32::NAN);
    assert!(win.cell_width.is_finite());
    assert!(win.total_height.is_finite());
    assert!(win.item_range.end <= desc.item_count);

    let cell = desc.cell_rect(0, f32::INFINITY);
    assert!(cell.is_some());
    if let Some(rect) = cell {
        assert!(rect.origin.x.is_finite() && rect.origin.y.is_finite());
    }
}

#[test]
fn slider_non_finite_bounds_and_interactions_never_panic() {
    let desc = SliderDesc::new(
        Rect::new(0.0, 0.0, 200.0, 32.0),
        "Volume",
        f32::NAN,
        f32::NAN,
        f32::INFINITY,
    )
    .with_snap_points(vec![f32::NAN, 0.5, f32::INFINITY])
    .with_snap_tolerance(f32::NAN);

    assert!(desc.value.is_finite());
    assert!(desc.ratio().is_finite());
    assert!(desc.snap_value(f32::NAN).is_finite());
    assert!(desc.tick_ratios().iter().all(|r| r.is_finite()));

    let ptr_val = value_from_pointer(Vec2::new(f32::NAN, f32::INFINITY), &desc);
    assert!(ptr_val.is_finite());

    let key_val = reduce_slider_key(&desc, SliderKey::PageUp);
    assert!(key_val.is_finite());

    // 极端有限范围也不得因 f32 差值溢出产生 NaN。
    let huge = SliderDesc::new(
        Rect::new(0.0, 0.0, 200.0, 32.0),
        "Range",
        0.0,
        -f32::MAX,
        f32::MAX,
    );
    assert!((huge.ratio_of(0.0) - 0.5).abs() < 1e-4);
}

#[test]
fn scrollbar_non_finite_inputs_stay_finite() {
    let bar = ScrollBarDesc::vertical(Rect::new(0.0, 0.0, 200.0, 100.0), f32::INFINITY, f32::NAN);
    assert!(!bar.is_overflowing());
    assert_eq!(bar.max_offset(), 0.0);
    let thumb = bar.thumb_rect();
    assert!(thumb.width().is_finite() && thumb.height().is_finite());

    let valid = ScrollBarDesc::vertical(Rect::new(0.0, 0.0, 200.0, 100.0), 500.0, f32::NAN);
    assert!(valid.is_overflowing());
    let drag = valid.offset_for_drag(f32::NAN, 10.0, f32::INFINITY);
    assert!(drag.is_finite());
    assert!(
        valid
            .jump_offset_for_track_click(Vec2::new(f32::NAN, 50.0))
            .is_none()
    );
    assert!(
        valid
            .page_offset_for_track_click(Vec2::new(195.0, f32::INFINITY))
            .is_none()
    );
}

#[test]
fn overlay_popup_placement_sanitizes_non_finite_inputs() {
    let placed = place_adaptive_popup(
        Rect::new(f32::NAN, 20.0, f32::INFINITY, 30.0),
        Vec2::new(f32::NAN, 120.0),
        Vec2::new(40.0, f32::INFINITY),
        Rect::new(0.0, 0.0, 800.0, 600.0),
        PopupPlacement::BottomStart,
        f32::NAN,
    );
    assert!(placed.rect.origin.x.is_finite() && placed.rect.origin.y.is_finite());
    assert!(placed.rect.size.x.is_finite() && placed.rect.size.y.is_finite());

    let combo = place_combo_popup(
        Rect::new(10.0, f32::INFINITY, 120.0, 32.0),
        Vec2::new(200.0, f32::NAN),
        f32::INFINITY,
        f32::NAN,
        Some(2),
        Rect::new(0.0, 0.0, 800.0, 600.0),
        f32::INFINITY,
    );
    assert!(combo.origin.x.is_finite() && combo.origin.y.is_finite());
    assert!(combo.size.x.is_finite() && combo.size.y.is_finite());
}

#[test]
fn curve_masonry_and_tree_table_boundary_safety() {
    let mut curve = CurveEditorState::new();
    curve.begin(CurveHandle::P1);
    assert!(!curve.drag_to(Vec2::new(f32::NAN, 0.5)));

    let mut grad = GradientEditorState::new();
    let sample = grad.color_at(f32::NAN);
    assert!(sample.r.is_finite() && sample.g.is_finite() && sample.b.is_finite());
    grad.add_stop(GradientStop {
        offset: f32::NAN,
        color: Color::WHITE,
    });
    assert!(grad.begin(0));
    assert!(!grad.drag_to(f32::INFINITY));

    let aspect = AspectRatioBoxDesc {
        bounds: Rect::new(f32::NAN, 0.0, f32::INFINITY, 100.0),
        ratio: f32::NAN,
    };
    let fitted = aspect.fit();
    assert!(fitted.origin.x.is_finite() && fitted.size.x.is_finite() && fitted.size.y.is_finite());

    let mut masonry = MasonryDesc::new(
        Rect::new(0.0, 0.0, 300.0, 200.0),
        0,
        vec![
            MasonryItem { height: f32::NAN },
            MasonryItem {
                height: f32::INFINITY,
            },
        ],
    );
    masonry.gap = f32::NAN;
    let rects = layout_masonry(&masonry);
    assert_eq!(rects.len(), 2);
    assert!(
        rects
            .iter()
            .all(|r| r.origin.y.is_finite() && r.size.y.is_finite())
    );

    let cols = vec![ColumnSpec::new("Name", 120.0)];
    let mut table = TreeTableState::new();
    assert!(!table.begin_resize(0, f32::NAN, &cols));
    assert!(table.begin_resize(0, 100.0, &cols));
    assert!(table.update_resize(f32::INFINITY, &cols).is_none());
}
