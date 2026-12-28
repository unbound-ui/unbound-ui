use unbound_input::{KeyChord, pick};
use unbound_math::{Rect, Vec2};
use unbound_text::{TextEngine, TextStyle};
use unbound_widgets::code_editor::{CodeEditorDesc, CodeEditorState, emit_code_editor};
use unbound_widgets::data_grid::{DataGridDesc, DataGridState, cell_node, emit_data_grid};
use unbound_widgets::hotkey_input::{
    HotkeyInputDesc, HotkeyInputState, emit_hotkey_input, hotkey_clear_node,
};
use unbound_widgets::pagination::{
    PaginationDesc, emit_pagination, pagination_next_node, pagination_page_node,
    pagination_prev_node,
};
use unbound_widgets::popconfirm::{
    PopconfirmDesc, emit_popconfirm, popconfirm_cancel_node, popconfirm_confirm_node,
};
use unbound_widgets::text_input::{
    TextEditState, TextInputDesc, TextInputVisual, clear_button_node, emit_text_input,
};
use unbound_widgets::timeline_track::{
    Keyframe, TimelineTrackDesc, TimelineTrackState, emit_timeline_track, timeline_keyframe_node,
    timeline_playhead_node,
};
use unbound_widgets::tour::{TourDesc, emit_tour, tour_next_node, tour_prev_node, tour_skip_node};
use unbound_widgets::transfer::{
    TransferDesc, TransferItem, TransferState, emit_transfer, move_left_node, move_right_node,
    transfer_item_node,
};
use unbound_widgets::{ControlState, SceneCollector};

#[test]
fn tour_leaves_target_hole_unblocked_and_registers_buttons() {
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let target = Rect::new(200.0, 150.0, 120.0, 48.0);
    let desc = TourDesc::new(viewport, target, "Step 1: Click target");
    let base_node = 1001_u64;
    let underlying_button = 42_u64;

    let mut scene = SceneCollector::new(1);
    let out = emit_tour(base_node, &desc, ControlState::default(), &[]);
    scene.push(base_node, out);

    scene.regions.push(unbound_input::HitRegion::new(
        underlying_button,
        unbound_widgets::switch::CONTROL_LAYER,
        10,
        target,
    ));

    let target_center = Vec2::new(260.0, 174.0);
    let hit = pick(&scene.regions, target_center).expect("underlying target should be pickable");
    assert_eq!(hit.node, underlying_button);

    let prev_id = tour_prev_node(base_node);
    let next_id = tour_next_node(base_node);
    let skip_id = tour_skip_node(base_node);
    assert!(scene.regions.iter().any(|r| r.node == prev_id));
    assert!(scene.regions.iter().any(|r| r.node == next_id));
    assert!(scene.regions.iter().any(|r| r.node == skip_id));
    assert!(
        scene
            .focus_tree()
            .is_focusable(unbound_input::FocusId::new(next_id))
    );
}

#[test]
fn popconfirm_confirm_and_cancel_buttons_have_distinct_hit_regions() {
    let rect = Rect::new(100.0, 100.0, 220.0, 96.0);
    let desc = PopconfirmDesc::new(rect, "Delete item?");
    let base = 2002_u64;

    let mut scene = SceneCollector::new(1);
    scene.push(
        base,
        emit_popconfirm(base, &desc, ControlState::default(), &[]),
    );

    let cancel_id = popconfirm_cancel_node(base);
    let confirm_id = popconfirm_confirm_node(base);

    let cancel_reg = scene
        .regions
        .iter()
        .find(|r| r.node == cancel_id)
        .expect("cancel sub-hit registered");
    let confirm_reg = scene
        .regions
        .iter()
        .find(|r| r.node == confirm_id)
        .expect("confirm sub-hit registered");

    let hit_cancel =
        pick(&scene.regions, cancel_reg.bounds.center()).expect("cancel button pickable");
    let hit_confirm =
        pick(&scene.regions, confirm_reg.bounds.center()).expect("confirm button pickable");

    assert_eq!(hit_cancel.node, cancel_id);
    assert_eq!(hit_confirm.node, confirm_id);
    assert_ne!(hit_cancel.node, hit_confirm.node);
}

#[test]
fn data_grid_addresses_individual_cells_and_navigates() {
    let rect = Rect::new(0.0, 0.0, 400.0, 200.0);
    let desc = DataGridDesc::new(rect, (0, 0), false);
    let base = 3003_u64;

    let mut scene = SceneCollector::new(1);
    scene.push(
        base,
        emit_data_grid(base, &desc, ControlState::default(), &[]),
    );

    let target_cell = desc.cell_rect(1, 2);
    let picked =
        pick(&scene.regions, target_cell.center()).expect("cell (1, 2) should be pickable");
    assert_eq!(picked.node, cell_node(base, 1, 2));

    let mut state = DataGridState::default();
    state.select_cell(1, 2);
    assert_eq!(state.active_cell, (1, 2));
    state.move_cell(2, -1, 4, 3);
    assert_eq!(state.active_cell, (3, 1));
}

#[test]
fn pagination_registers_page_and_arrow_sub_hits() {
    let rect = Rect::new(0.0, 0.0, 360.0, 36.0);
    let desc = PaginationDesc::new(rect, 10, 3);
    let base = 4004_u64;

    let mut scene = SceneCollector::new(1);
    scene.push(
        base,
        emit_pagination(base, &desc, ControlState::default(), &[]),
    );

    assert!(
        scene
            .regions
            .iter()
            .any(|r| r.node == pagination_prev_node(base))
    );
    assert!(
        scene
            .regions
            .iter()
            .any(|r| r.node == pagination_next_node(base))
    );
    assert!(
        scene
            .regions
            .iter()
            .any(|r| r.node == pagination_page_node(base, 3))
    );
}

#[test]
fn transfer_registers_action_buttons_and_moves_checked_items() {
    let rect = Rect::new(0.0, 0.0, 420.0, 220.0);
    let mut st = TransferState {
        items: vec![
            TransferItem {
                key: 1,
                label: "Alpha".to_owned(),
                in_target: false,
                checked: true,
            },
            TransferItem {
                key: 2,
                label: "Beta".to_owned(),
                in_target: false,
                checked: false,
            },
        ],
    };
    let desc = TransferDesc::new(rect, 2, 0).with_items(st.items.clone());
    let base = 5005_u64;

    let mut scene = SceneCollector::new(1);
    scene.push(
        base,
        emit_transfer(base, &desc, ControlState::default(), &[]),
    );

    assert!(
        scene
            .regions
            .iter()
            .any(|r| r.node == move_right_node(base))
    );
    assert!(scene.regions.iter().any(|r| r.node == move_left_node(base)));
    assert!(
        scene
            .regions
            .iter()
            .any(|r| r.node == transfer_item_node(base, 1))
    );

    let moved = st.move_checked(true);
    assert_eq!(moved, 1);
    assert!(st.items[0].in_target);
    assert!(!st.items[1].in_target);
}

#[test]
fn timeline_track_registers_keyframes_and_playhead_and_scrubs() {
    let rect = Rect::new(0.0, 0.0, 400.0, 120.0);
    let keyframes = vec![
        Keyframe {
            track: 0,
            time: 1.0,
        },
        Keyframe {
            track: 1,
            time: 3.5,
        },
    ];
    let desc = TimelineTrackDesc::new(rect, 2.0, 5.0, keyframes.clone());
    let base = 6006_u64;

    let mut scene = SceneCollector::new(1);
    scene.push(
        base,
        emit_timeline_track(base, &desc, ControlState::default(), &[]),
    );

    assert!(
        scene
            .regions
            .iter()
            .any(|r| r.node == timeline_keyframe_node(base, 0))
    );
    assert!(
        scene
            .regions
            .iter()
            .any(|r| r.node == timeline_keyframe_node(base, 1))
    );
    assert!(
        scene
            .regions
            .iter()
            .any(|r| r.node == timeline_playhead_node(base))
    );

    let mut state = TimelineTrackState {
        playhead: 2.0,
        duration: 5.0,
        keyframes,
    };
    state.scrub(4.25);
    assert!((state.playhead - 4.25).abs() < 1e-5);
}

#[test]
fn shaped_text_hit_testing_and_text_edit_pointer_selection() {
    let mut engine = TextEngine::new();
    let text = "Hello world";
    let shaped = engine.shape(text, &TextStyle::sized(16.0));

    let start_caret = shaped.caret_rect_at(0);
    let end_caret = shaped.caret_rect_at(text.len());
    assert!(end_caret.origin.x > start_caret.origin.x);

    let rects = shaped.selection_rects(0..5);
    assert!(!rects.is_empty());

    let mut edit = TextEditState::with_text(text);
    edit.pointer_down_at(&shaped, 0.0, false);
    assert_eq!(edit.cursor(), 0);
    edit.drag_to(&shaped, end_caret.origin.x + 10.0);
    assert_eq!(edit.selection(), Some((0, text.len())));
    edit.triple_click();
    assert_eq!(edit.selection(), Some((0, text.len())));

    let input_desc = TextInputDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0)).clearable(true);
    let base = 7007_u64;
    let out = emit_text_input(
        base,
        &input_desc,
        ControlState::default(),
        &edit,
        &TextInputVisual::default(),
        &mut [],
    );
    assert!(
        out.sub_hits
            .iter()
            .any(|r| r.node == clear_button_node(base))
    );
}

#[test]
fn code_editor_matching_bracket_and_hotkey_recording() {
    let mut state = CodeEditorState::new("fn main() {\n    let x = (1 + 2);\n}");
    state.cursor_line = 0;
    state.cursor_col = 7;
    assert_eq!(state.find_matching_bracket(), Some((0, 8)));
    state.cursor_col = 10;
    assert_eq!(state.find_matching_bracket(), Some((2, 0)));

    let desc = CodeEditorDesc::new(Rect::new(0.0, 0.0, 400.0, 240.0), 3, 0)
        .with_cursor_col(4)
        .with_selection(Some((0, 7)))
        .with_matching_bracket(Some((0, 8)));
    let out = emit_code_editor(8008, &desc, ControlState::default(), &[]);
    assert_eq!(out.primitives.len(), 6);

    let mut hk = HotkeyInputState::default();
    hk.start_recording();
    let mut chord = KeyChord::character('k');
    chord.ctrl = true;
    assert!(hk.handle_key(chord, &[]));
    assert!(!hk.conflict);
    hk.start_recording();
    assert!(!hk.handle_key(chord, &[chord]));
    assert!(hk.conflict);

    let hk_desc = HotkeyInputDesc::new(Rect::new(0.0, 0.0, 160.0, 32.0), "Ctrl+K");
    let hk_out = emit_hotkey_input(9009, &hk_desc, ControlState::default(), &[]);
    assert!(
        hk_out
            .sub_hits
            .iter()
            .any(|r| r.node == hotkey_clear_node(9009))
    );
}

#[test]
fn autocomplete_shapes_suggestions_and_selects_items_and_generic_table_scrolls() {
    use unbound_input::KeyName;
    use unbound_widgets::autocomplete::AutoCompleteDesc;
    use unbound_widgets::ergonomics::{TextCtx, UiWidget, WidgetInputEvent};
    use unbound_widgets::generic_data_table::{DataColumnSpec, GenericDataTableDesc};
    use unbound_widgets::hotkey_input::format_key_chord;

    let mut engine = TextEngine::new();
    let mut cache = unbound_text::GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    let ac_desc = AutoCompleteDesc::input(
        "vk",
        vec![
            "vkCmdDrawIndexed".to_owned(),
            "vkCmdDispatch".to_owned(),
            "dx12ExecuteIndirect".to_owned(),
        ],
    );
    let mut ac_state = ac_desc.initial_state();
    ac_state.open = true;
    let rect = Rect::new(20.0, 20.0, 240.0, 32.0);
    let out_open = ac_desc.emit_laid_out(
        9100,
        rect,
        ControlState::default(),
        &ac_state,
        &mut text_ctx,
    );
    assert_eq!(
        out_open.overlays.len(),
        1,
        "open AutoComplete must emit suggestion popup overlay"
    );
    assert_eq!(
        out_open.overlays[0].a11y.len(),
        2,
        "only 2 vk* suggestions match query"
    );
    assert!(
        out_open.payloads.len() + out_open.overlays[0].payloads.len() > 2,
        "open AutoComplete must emit glyph payloads for both input value and suggestion rows"
    );

    assert!(
        ac_desc
            .reduce(
                &mut ac_state,
                rect,
                &WidgetInputEvent::KeyDown(KeyChord::named("ArrowDown")),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert!(
        ac_desc
            .reduce(
                &mut ac_state,
                rect,
                &WidgetInputEvent::KeyDown(KeyChord::named("Enter")),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(ac_state.query, "vkCmdDispatch");
    assert!(!ac_state.open);

    let chord = KeyChord {
        key: KeyName::Char('k'),
        ctrl: true,
        shift: true,
        alt: false,
        meta: false,
    };
    assert_eq!(format_key_chord(&chord), "Ctrl+Shift+K");

    let cols = vec![
        DataColumnSpec::new("id", "ID", 80.0),
        DataColumnSpec::new("name", "Name", 120.0),
    ];
    let rows: Vec<Vec<String>> = (0..10)
        .map(|i| vec![format!("{i}"), format!("Item {i}")])
        .collect();
    let table_desc = GenericDataTableDesc::table(cols, 4).with_rows(rows);
    let stretched = table_desc.effective_column_widths(400.0);
    assert!((stretched.iter().sum::<f32>() - 400.0).abs() < 1e-3);

    let mut table_state = table_desc.initial_state();
    let table_rect = Rect::new(0.0, 0.0, 400.0, 200.0);
    assert!(
        table_desc
            .reduce(
                &mut table_state,
                table_rect,
                &WidgetInputEvent::Wheel {
                    delta: Vec2::new(0.0, -2.0)
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(table_state.first_row_index(table_desc.row_height, 10, 4), 2);
}

#[test]
fn row_widgets_default_to_default_cursor_and_keep_direct_actions_pointer() {
    use accesskit::Role;
    use unbound_input::CursorKind;
    use unbound_widgets::ergonomics::UiWidget;
    use unbound_widgets::generic_data_table::{
        DataColumnSpec, GenericDataTableDesc, emit_generic_data_table,
    };
    use unbound_widgets::grid_view::{GridViewDesc, emit_grid_view};
    use unbound_widgets::{
        DagInputNode, DagLayoutEngine, DagNodeId, DagTableDesc, DagTableRow, DagTableState,
        RowEmphasis, emit_dag_table,
    };
    use unbound_widgets::items_view::{ItemsViewDesc, emit_items_view};
    use unbound_widgets::list_box::{ListBoxDesc, emit_list_box};
    use unbound_widgets::scroll::ScrollPersistence;
    use unbound_widgets::table::{ColumnSpec, TableDesc, TableRow, TableState, emit_table};
    use unbound_widgets::tree_table::{TreeTableDesc, TreeTableState, emit_tree_table};
    use unbound_widgets::tree_view::{
        TreeRow, TreeViewDesc, TreeViewRow, TreeViewTokens, emit_tree_row,
    };
    use unbound_widgets::virtual_grid::{VirtualGridDesc, VirtualGridState, emit_virtual_grid};
    use unbound_widgets::virtual_masonry::{
        VirtualMasonryDesc, VirtualMasonryState, emit_virtual_masonry,
    };

    let rect = Rect::new(0.0, 0.0, 400.0, 240.0);
    let control = ControlState::default();

    let tree_desc = TreeViewDesc::new(rect);
    let tree_row = TreeViewRow {
        row: TreeRow {
            id: 1,
            logical_id: 1,
            depth: 0,
            has_children: true,
            expanded: false,
            is_loaded: true,
            is_loading: false,
        },
        item: 0,
        rect: Rect::new(0.0, 0.0, 400.0, 28.0),
    };
    let tree_out = emit_tree_row(
        &tree_desc,
        &tree_row,
        false,
        control,
        &[],
        TreeViewTokens::standard(),
    );
    assert_eq!(
        tree_out.hit.expect("tree row hit").cursor,
        Some(CursorKind::Default)
    );
    let toggle_key = tree_out
        .sub_a11y
        .iter()
        .find(|(_, node)| node.role == Role::Button)
        .map(|(key, _)| *key)
        .expect("tree branch toggle button a11y");
    let toggle_hit = tree_out
        .sub_hits
        .iter()
        .find(|hit| hit.node == toggle_key)
        .expect("tree branch toggle hit");
    assert_eq!(toggle_hit.cursor, Some(CursorKind::Pointer));

    let list_desc = ListBoxDesc::new(rect, ["Alpha", "Beta"]);
    let list_out = emit_list_box(10, &list_desc, control, &mut []);
    assert_eq!(
        list_out.hit.expect("list box hit").cursor,
        Some(CursorKind::Default)
    );
    assert!(
        !list_out.sub_hits.is_empty()
            && list_out
                .sub_hits
                .iter()
                .all(|hit| hit.cursor == Some(CursorKind::Default))
    );

    let items_desc = ItemsViewDesc::new(rect, 3);
    let items_out = emit_items_view(20, &items_desc, control, &mut []);
    assert_eq!(
        items_out.hit.expect("items view hit").cursor,
        Some(CursorKind::Default)
    );
    assert!(
        !items_out.sub_hits.is_empty()
            && items_out
                .sub_hits
                .iter()
                .all(|hit| hit.cursor == Some(CursorKind::Default))
    );

    let grid_desc = GridViewDesc::new(rect, 2, 2);
    let grid_out = emit_grid_view(30, &grid_desc, control, &mut []);
    assert_eq!(
        grid_out.hit.expect("grid view hit").cursor,
        Some(CursorKind::Default)
    );
    assert!(
        !grid_out.sub_hits.is_empty()
            && grid_out
                .sub_hits
                .iter()
                .all(|hit| hit.cursor == Some(CursorKind::Default))
    );

    let table_desc = TableDesc::new(rect, vec![ColumnSpec::new("Name", 160.0)]);
    let table_state = TableState::new();
    let table_rows = [TableRow {
        index: 0,
        glyphs: &[],
    }];
    let table_out = emit_table(40, &table_desc, &table_state, &table_rows, &[], control);
    assert_eq!(
        table_out.hit.expect("table root hit").cursor,
        Some(CursorKind::Default)
    );
    let table_row_key = table_out
        .sub_a11y
        .iter()
        .find(|(_, node)| node.role == Role::Row)
        .map(|(key, _)| *key)
        .expect("table row a11y");
    let table_row_hit = table_out
        .sub_hits
        .iter()
        .find(|hit| hit.node == table_row_key)
        .expect("table row hit");
    assert_eq!(table_row_hit.cursor, Some(CursorKind::Default));
    let header_key = table_out
        .sub_a11y
        .iter()
        .find(|(_, node)| node.role == Role::ColumnHeader)
        .map(|(key, _)| *key)
        .expect("table header a11y");
    let header_hit = table_out
        .sub_hits
        .iter()
        .find(|hit| hit.node == header_key)
        .expect("table header hit");
    assert_eq!(header_hit.cursor, Some(CursorKind::Pointer));

    let data_grid_desc = DataGridDesc::new(rect, (0, 0), false);
    let data_grid_out = emit_data_grid(50, &data_grid_desc, control, &[]);
    assert_eq!(
        data_grid_out.hit.expect("data grid root hit").cursor,
        Some(CursorKind::Default)
    );
    assert!(
        !data_grid_out.sub_hits.is_empty()
            && data_grid_out
                .sub_hits
                .iter()
                .all(|hit| hit.cursor == Some(CursorKind::Default))
    );

    let tree_table_desc = TreeTableDesc::new(rect, vec![ColumnSpec::new("Name", 160.0)]);
    let tree_table_state = TreeTableState::new();
    let tree_table_out = emit_tree_table(60, &tree_table_desc, &tree_table_state, control);
    assert_eq!(
        tree_table_out.hit.expect("tree table hit").cursor,
        Some(CursorKind::Default)
    );

    let vgrid_desc = VirtualGridDesc::new(rect, 4);
    let vgrid_state = VirtualGridState::new();
    let vgrid_out = emit_virtual_grid(70, &vgrid_desc, &vgrid_state, control, &[]);
    assert_eq!(
        vgrid_out.hit.expect("virtual grid root hit").cursor,
        Some(CursorKind::Default)
    );
    let vgrid_cell_key = vgrid_out
        .sub_a11y
        .iter()
        .find(|(_, node)| node.role == Role::Cell)
        .map(|(key, _)| *key)
        .expect("virtual grid cell a11y");
    let vgrid_cell_hit = vgrid_out
        .sub_hits
        .iter()
        .find(|hit| hit.node == vgrid_cell_key)
        .expect("virtual grid cell hit");
    assert_eq!(vgrid_cell_hit.cursor, Some(CursorKind::Default));

    let masonry_desc = VirtualMasonryDesc::new(rect, 2);
    let masonry_state = VirtualMasonryState::new();
    let masonry_out = emit_virtual_masonry(80, &masonry_desc, &masonry_state, control);
    assert_eq!(
        masonry_out.hit.expect("virtual masonry hit").cursor,
        Some(CursorKind::Default)
    );

    let mut dag_engine = DagLayoutEngine::new();
    let dag_parents: [DagNodeId; 0] = [];
    dag_engine.push_batch(&[DagInputNode::new(DagNodeId(1), &dag_parents)]);
    let dag_layout = dag_engine.into_result();
    let dag_desc = DagTableDesc::new(
        rect,
        vec![ColumnSpec::new("Summary", 180.0)],
        ScrollPersistence::Ephemeral,
    );
    let dag_state = DagTableState::new();
    let dag_rows: Vec<DagTableRow<'_>> = dag_layout
        .rows
        .iter()
        .enumerate()
        .map(|(index, layout)| DagTableRow {
            index,
            layout,
            emphasis: RowEmphasis::Normal,
            cell_glyphs: &[],
        })
        .collect();
    let dag_out = emit_dag_table(
        90,
        &dag_desc,
        &dag_state,
        dag_layout.rows.len(),
        dag_layout.max_lanes,
        &dag_rows,
        &[],
        control,
    );
    assert_eq!(
        dag_out.hit.expect("dag table root hit").cursor,
        Some(CursorKind::Default)
    );
    let dag_row_key = dag_out
        .sub_a11y
        .iter()
        .find(|(_, node)| node.role == Role::Row)
        .map(|(key, _)| *key)
        .expect("dag row a11y");
    let dag_row_hit = dag_out
        .sub_hits
        .iter()
        .find(|hit| hit.node == dag_row_key)
        .expect("dag row hit");
    assert_eq!(dag_row_hit.cursor, Some(CursorKind::Default));

    let gdt_cols = vec![DataColumnSpec::new("id", "ID", 80.0)];
    let gdt_desc = GenericDataTableDesc::table(gdt_cols, 4);
    let gdt_state = gdt_desc.initial_state();
    let gdt_out = emit_generic_data_table(100, &gdt_desc, &gdt_state, control, &[]);
    assert_eq!(
        gdt_out.hit.expect("generic data table hit").cursor,
        Some(CursorKind::Default)
    );
}

