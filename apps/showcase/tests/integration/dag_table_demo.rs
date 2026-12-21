//! 展厅 `PageId::DagTable` 通用 DAG 泳道表格与行内多徽标折叠条集成测试（#2205 / ADR-0145）。

use showcase::pages::dag_table::{
    KEY_DAG_APPEND_BATCH, KEY_DAG_DENSITY_BALANCED, KEY_DAG_DENSITY_COMPACT,
    KEY_DAG_RESET_LANE_WIDTH, KEY_DAG_SCROLL_NEAR_END, KEY_DAG_SEL_EXTENDED, KEY_DAG_SEL_SINGLE,
    KEY_DAG_TABLE, KEY_DAG_THEME_DARK, KEY_DAG_THEME_HC, KEY_DAG_THEME_LIGHT, dag_badge_strip_node,
};
use showcase::pages::{CategoryId, PageId};
use showcase::shell::GalleryApp;
use unbound_app::{AppRuntime, Locale};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_theme::ThemeKind;
use unbound_ui::widgets::{
    DagSelectionMode, DagTableDensity, dag_lane_resize_node, dag_row_node,
    inline_badge_overflow_node,
};

/// 辅助函数：从外壳本帧命中区域表中查找指定节点矩形。
fn region_rect(rt: &AppRuntime<GalleryApp>, node: u64) -> Option<Rect> {
    rt.application()
        .regions
        .iter()
        .find(|region| region.node == node)
        .map(|region| region.bounds)
}

/// 辅助函数：在运行时中查找控件中心并点击。
fn click_widget(rt: &mut AppRuntime<GalleryApp>, node: u64) {
    let rect =
        region_rect(rt, node).unwrap_or_else(|| panic!("expected widget rect for node {node:#x}"));
    let pos = rect.center();
    let _ = rt.pointer_move(pos);
    let _ = rt.pointer_down(pos, PointerButton::Left);
    let _ = rt.pointer_up(pos, PointerButton::Left);
    let _ = rt.step_logic_frame(0.016);
}

#[test]
fn dag_table_page_metadata_and_i18n_search_contract() {
    assert_eq!(PageId::DagTable.category(), CategoryId::Collections);
    assert!(CategoryId::Collections.pages().contains(&PageId::DagTable));
    assert_eq!(PageId::ALL[PageId::DagTable.index()], PageId::DagTable);

    let en = PageId::DagTable.info();
    assert!(!en.title.is_empty());
    assert!(!en.description.is_empty());

    let zh = PageId::DagTable.localized_info(Locale::ZhCn);
    assert!(zh.title.contains("DAG"));
    assert!(PageId::DagTable.matches("dag"));
    assert!(PageId::DagTable.matches("泳道")); // lang-ok: zh-CN search query test
}

#[test]
fn dag_table_page_covers_density_themes_resize_overflow_and_all_six_events() {
    let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1280.0, 920.0));
    rt.application_mut().navigate(PageId::DagTable);
    let _ = rt.step_logic_frame(0.016);

    // 1. 密度切换：Balanced (32px) <-> Compact (28px)。
    assert_eq!(
        rt.application().state.dag_table_demo.density,
        DagTableDensity::Balanced
    );
    click_widget(&mut rt, KEY_DAG_DENSITY_COMPACT);
    assert_eq!(
        rt.application().state.dag_table_demo.density,
        DagTableDensity::Compact
    );
    click_widget(&mut rt, KEY_DAG_DENSITY_BALANCED);
    assert_eq!(
        rt.application().state.dag_table_demo.density,
        DagTableDensity::Balanced
    );

    // 2. 三主题切换：Light / Dark / HighContrast。
    click_widget(&mut rt, KEY_DAG_THEME_DARK);
    assert_eq!(rt.application().state.theme, ThemeKind::Dark);
    click_widget(&mut rt, KEY_DAG_THEME_HC);
    assert_eq!(rt.application().state.theme, ThemeKind::HighContrast);
    click_widget(&mut rt, KEY_DAG_THEME_LIGHT);
    assert_eq!(rt.application().state.theme, ThemeKind::Light);

    // 3. 冻结泳道列拖拽调宽与重置。
    let resize_handle = dag_lane_resize_node(KEY_DAG_TABLE);
    let handle_rect =
        region_rect(&rt, resize_handle).expect("frozen lane column resize handle rect");
    let before_w = {
        let demo = &rt.application().state.dag_table_demo;
        let desc = demo.build_desc(demo.last_table_rect.get(), false);
        demo.table_state.lane_column_width(&desc, demo.max_lanes)
    };
    let start = handle_rect.center();
    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(start.x + 60.0, start.y));
    let _ = rt.step_logic_frame(0.016);
    let _ = rt.pointer_up(Vec2::new(start.x + 60.0, start.y), PointerButton::Left);
    let _ = rt.step_logic_frame(0.016);
    let after_w = {
        let demo = &rt.application().state.dag_table_demo;
        let desc = demo.build_desc(demo.last_table_rect.get(), false);
        demo.table_state.lane_column_width(&desc, demo.max_lanes)
    };
    assert!(
        after_w > before_w + 20.0,
        "dragging lane resize handle must widen lane column ({before_w} -> {after_w})"
    );
    click_widget(&mut rt, KEY_DAG_RESET_LANE_WIDTH);
    let reset_w = {
        let demo = &rt.application().state.dag_table_demo;
        let desc = demo.build_desc(demo.last_table_rect.get(), false);
        demo.table_state.lane_column_width(&desc, demo.max_lanes)
    };
    assert!(
        (reset_w - before_w).abs() < 1.0,
        "reset must restore auto lane column width ({reset_w} vs {before_w})"
    );

    // 4. InlineBadgeStrip `+N` 溢出胶囊点击弹出隐藏徽标列表（第 1 行含 5 枚标签触发折叠）。
    let overflow_node = inline_badge_overflow_node(dag_badge_strip_node(1));
    if region_rect(&rt, overflow_node).is_some() {
        click_widget(&mut rt, overflow_node);
        assert!(
            rt.application()
                .state
                .dag_table_demo
                .active_overflow_tooltip
                .as_ref()
                .is_some_and(|(row, hidden)| *row == 1 && !hidden.is_empty()),
            "clicking +N overflow pill must surface hidden badge labels"
        );
    }

    // 5. 单选 / 扩展多选切换 + 6 类解耦事件验证（Click / DoubleClick / SelectionChanged / ContextMenu / Hover / ScrollNearEnd）。
    click_widget(&mut rt, KEY_DAG_SEL_SINGLE);
    assert_eq!(
        rt.application().state.dag_table_demo.selection_mode,
        DagSelectionMode::Single
    );
    click_widget(&mut rt, KEY_DAG_SEL_EXTENDED);
    assert_eq!(
        rt.application().state.dag_table_demo.selection_mode,
        DagSelectionMode::Extended
    );

    let row2_node = dag_row_node(KEY_DAG_TABLE, 2);
    let row2_rect = region_rect(&rt, row2_node).expect("row 2 rect");
    let row2_pos = Vec2::new(row2_rect.max().x - 40.0, row2_rect.center().y);

    // 悬停 + 单击
    let _ = rt.pointer_move(row2_pos);
    let _ = rt.step_logic_frame(0.016);
    let _ = rt.pointer_down(row2_pos, PointerButton::Left);
    let _ = rt.pointer_up(row2_pos, PointerButton::Left);
    let _ = rt.step_logic_frame(0.016);

    // 双击（短间隔二次点击）
    let _ = rt.pointer_down(row2_pos, PointerButton::Left);
    let _ = rt.pointer_up(row2_pos, PointerButton::Left);
    let _ = rt.step_logic_frame(0.016);

    // 右键上下文菜单
    let _ = rt.pointer_down(row2_pos, PointerButton::Right);
    let _ = rt.pointer_up(row2_pos, PointerButton::Right);
    let _ = rt.step_logic_frame(0.016);

    // 滚动接近末尾触发 `ScrollNearEnd` 自动追加下一批 + 手动追加一批
    let initial_rows = rt.application().state.dag_table_demo.rows.len();
    click_widget(&mut rt, KEY_DAG_SCROLL_NEAR_END);
    let after_near_end_rows = rt.application().state.dag_table_demo.rows.len();
    assert!(
        after_near_end_rows > initial_rows,
        "ScrollNearEnd must append next topology batch ({initial_rows} -> {after_near_end_rows})"
    );
    click_widget(&mut rt, KEY_DAG_APPEND_BATCH);
    assert!(rt.application().state.dag_table_demo.rows.len() > after_near_end_rows);

    let demo = &rt.application().state.dag_table_demo;
    assert!(demo.click_count >= 1, "expected RowClicked event");
    assert!(
        demo.double_click_count >= 1,
        "expected RowDoubleClicked event"
    );
    assert!(
        demo.selection_change_count >= 1,
        "expected SelectionChanged event"
    );
    assert!(
        demo.context_menu_count >= 1,
        "expected RowContextMenuRequested event"
    );
    assert!(
        demo.hover_change_count >= 1,
        "expected RowHoverChanged event"
    );
    assert!(
        demo.scroll_near_end_count >= 1,
        "expected ScrollNearEnd event"
    );
}
