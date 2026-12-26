use unbound_gpu::data::PrimType;
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{SurfaceOverride, SurfaceStyle, Token};
use unbound_widgets::dag_table::SelectionMode;
use unbound_widgets::elided_text::{ELLIPSIS, ElideMode};
use unbound_widgets::{
    ColumnSpec, ControlState, DAG_LANE_COLUMN_AUTO_MAX_WIDTH, DAG_LANE_PITCH_BALANCED,
    DAG_LANE_PITCH_COMPACT, DAG_ROW_HEIGHT_BALANCED, DAG_ROW_HEIGHT_COMPACT,
    DAG_STROKE_WIDTH_HIGH_CONTRAST, DAG_STROKE_WIDTH_STANDARD, DagEdgeSegment, DagInputNode,
    DagLayoutEngine, DagNodeGlyph, DagNodeId, DagPassthroughScratch, DagTableDensity, DagTableDesc,
    DagTableEvent, DagTableRow, DagTableState, EdgeStyle, INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO,
    INLINE_BADGE_DEFAULT_MAX_WIDTH, InlineBadgeItem, InlineBadgeStripDesc, LaneColorSlot,
    LaneIndex, PersistKey, RowEmphasis, ScrollPersistence, SelectionModifiers,
    dag_lane_resize_node, dag_row_node, emit_dag_table, emit_inline_badge_strip,
    inline_badge_overflow_node, measure_inline_badge_strip, merge_passthrough_runs,
    merge_passthrough_runs_into, recommended_lane_column_width,
};

fn mono_measure(text: &str) -> f32 {
    text.chars().count() as f32 * 7.0
}

#[test]
fn inline_badge_strip_elides_single_badge_at_140px_end_and_middle_without_bare_ellipsis() {
    let container = Rect::new(100.0, 20.0, 800.0, 32.0);
    let long_end = "release/2026-12-production-deployment-candidate-alpha-build";
    let long_mid = "workspaces/alpha-team/submodules/pipeline/artifacts/build-42.tar";

    let desc = InlineBadgeStripDesc::new(
        container,
        vec![
            InlineBadgeItem::new(long_end)
                .with_priority(10)
                .with_elide_mode(ElideMode::End),
            InlineBadgeItem::new(long_mid)
                .with_priority(8)
                .with_elide_mode(ElideMode::Middle)
                .with_lane_dot(LaneColorSlot(2)),
        ],
    );
    assert_eq!(desc.max_badge_width, INLINE_BADGE_DEFAULT_MAX_WIDTH);

    let layout = measure_inline_badge_strip(&desc, mono_measure);
    assert_eq!(layout.visible.len(), 2);
    assert!(layout.overflow.is_none());

    for placed in &layout.visible {
        assert!(
            placed.rect.size.x <= INLINE_BADGE_DEFAULT_MAX_WIDTH + 0.01,
            "badge width {} exceeded 140px",
            placed.rect.size.x
        );
        assert!(placed.was_elided);
        assert_ne!(placed.display_text, ELLIPSIS);
        assert!(placed.display_text.contains(ELLIPSIS));
    }
    assert!(layout.visible[0].display_text.ends_with(ELLIPSIS));
    assert!(layout.visible[1].display_text.ends_with("build-42.tar"));
    assert_eq!(layout.visible[1].dot_token, Some(Token::dag_lane(2)));
    assert!(layout.visible[1].dot_rect.is_some());
}

#[test]
fn inline_badge_strip_caps_at_45_percent_folds_by_priority_and_exposes_overflow_rect() {
    let container = Rect::new(20.0, 10.0, 400.0, 32.0);
    let desc = InlineBadgeStripDesc::new(
        container,
        vec![
            InlineBadgeItem::new("low-priority-tag").with_priority(1),
            InlineBadgeItem::new("high-priority").with_priority(100),
            InlineBadgeItem::new("mid-priority").with_priority(50),
            InlineBadgeItem::new("secondary-tag").with_priority(20),
        ],
    )
    .with_max_column_ratio(0.8);

    let layout = measure_inline_badge_strip(&desc, mono_measure);
    assert!((layout.strip_budget - 400.0 * INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO).abs() < 0.01);
    assert!(
        layout.total_width <= layout.strip_budget + 0.01,
        "total_width {} exceeded 45% budget {}",
        layout.total_width,
        layout.strip_budget
    );

    assert!(!layout.visible.is_empty());
    assert_eq!(layout.visible[0].source_index, 1);

    let overflow = layout.overflow.as_ref().expect("expected +N overflow pill");
    assert_eq!(overflow.count, overflow.hidden_indices.len());
    assert_eq!(overflow.label, format!("+{}", overflow.count));
    assert!(overflow.rect.size.x > 0.0 && overflow.rect.size.y > 0.0);
    assert_eq!(layout.visible.len() + overflow.hidden_indices.len(), 4);
    assert!(overflow.hidden_indices.contains(&0));
    assert!(layout.remaining_text_x >= container.origin.x + layout.total_width);

    let out = emit_inline_badge_strip(9001, &desc, &layout, &[], &[]);
    let overflow_key = inline_badge_overflow_node(9001);
    assert!(out.sub_hits.iter().any(|hit| hit.node == overflow_key));
}

#[test]
fn inline_badge_strip_never_degenerates_to_bare_ellipsis_under_narrow_budget() {
    let container = Rect::new(0.0, 0.0, 120.0, 28.0);
    let desc = InlineBadgeStripDesc::new(
        container,
        vec![
            InlineBadgeItem::new("extremely-long-label-alpha").with_priority(10),
            InlineBadgeItem::new("extremely-long-label-beta").with_priority(5),
        ],
    )
    .with_max_badge_width(24.0);

    let layout = measure_inline_badge_strip(&desc, mono_measure);
    assert!(layout.visible.is_empty());
    let overflow = layout.overflow.expect("should fold into +2 capsule");
    assert_eq!(overflow.label, "+2");
    assert_eq!(overflow.hidden_indices, vec![0, 1]);
}

fn sample_dag_layout() -> unbound_widgets::DagLayoutResult {
    let mut engine = DagLayoutEngine::new();
    let p1 = [DagNodeId(2), DagNodeId(3)];
    let p2 = [DagNodeId(4)];
    let p3 = [DagNodeId(4)];
    let p4 = [DagNodeId(5)];
    let p5 = [DagNodeId(6)];
    let p6 = [DagNodeId(7)];
    let p7: [DagNodeId; 0] = [];
    let batch = [
        DagInputNode::new(DagNodeId(1), &p1).with_glyph(DagNodeGlyph::DoubleRing),
        DagInputNode::new(DagNodeId(2), &p2).with_glyph(DagNodeGlyph::SolidDot),
        DagInputNode::new(DagNodeId(3), &p3)
            .with_glyph(DagNodeGlyph::HollowRing)
            .with_edge_style(EdgeStyle::Dashed),
        DagInputNode::new(DagNodeId(4), &p4).with_glyph(DagNodeGlyph::Diamond),
        DagInputNode::new(DagNodeId(5), &p5).with_glyph(DagNodeGlyph::SolidDot),
        DagInputNode::new(DagNodeId(6), &p6).with_glyph(DagNodeGlyph::SolidDot),
        DagInputNode::new(DagNodeId(7), &p7).with_glyph(DagNodeGlyph::SolidDot),
    ];
    engine.push_batch(&batch);
    engine.into_result()
}

#[test]
fn dag_table_single_scroll_host_zero_misalignment_and_explicit_persistence() {
    let rect = Rect::new(10.0, 20.0, 900.0, 352.0);
    let cols = vec![
        ColumnSpec::new("Summary", 420.0),
        ColumnSpec::new("Owner", 160.0),
    ];
    let persistence = ScrollPersistence::Persist(PersistKey::new("dag.main.table"));
    let desc = DagTableDesc::new(rect, cols, persistence.clone());

    let mut state = DagTableState::new();
    let total_rows = 100_000usize;
    let target_offset = 1_600_012.5_f64;
    let _ = state.jump_to_offset_f64(&desc, total_rows, target_offset);

    let lane_w = state.lane_column_width(&desc, 4);
    let visible = state.visible_range(&desc, total_rows);
    assert!(!visible.is_empty());

    for row_idx in visible.clone() {
        let lane_rect = desc.lane_cell_rect(row_idx, state.scroll_y_f64(), lane_w);
        let data0 = desc
            .data_cell_rect(row_idx, 0, state.scroll_y_f64(), lane_w)
            .expect("data column 0");
        let data1 = desc
            .data_cell_rect(row_idx, 1, state.scroll_y_f64(), lane_w)
            .expect("data column 1");
        assert_eq!(lane_rect.origin.y, data0.origin.y);
        assert_eq!(lane_rect.origin.y, data1.origin.y);
        assert_eq!(lane_rect.size.y, data0.size.y);
        assert_eq!(lane_rect.size.y, DAG_ROW_HEIGHT_BALANCED);
    }

    let layout_res = sample_dag_layout();
    let visible_rows: Vec<DagTableRow<'_>> = layout_res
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
    let mut top_state = DagTableState::new();
    let _ = top_state.jump_to_offset_f64(&desc, layout_res.rows.len(), 0.0);
    let out = emit_dag_table(
        777,
        &desc,
        &top_state,
        layout_res.rows.len(),
        layout_res.max_lanes,
        &visible_rows,
        &[],
        ControlState::default(),
    );
    assert_eq!(out.scroll_areas.len(), 1);
    assert_eq!(out.scroll_areas[0].persistence, persistence);
    assert_eq!(out.surfaces.len(), 1);
    assert_eq!(
        out.surfaces[0].surface_override,
        Some(SurfaceOverride::Style(SurfaceStyle::Solid))
    );

    let scroll_desc = DagTableDesc::new(
        Rect::new(10.0, 20.0, 900.0, 152.0),
        vec![
            ColumnSpec::new("Summary", 420.0),
            ColumnSpec::new("Owner", 160.0),
        ],
        persistence,
    );
    let body = scroll_desc.body_rect();
    let header = scroll_desc.header_rect();
    let sample_glyph = [GlyphQuad {
        rect: Rect::new(120.0, body.origin.y + 8.0, 10.0, 14.0),
        uv: [0.0, 0.0, 0.5, 0.5],
        layer: 0,
        msdf: false,
        color: false,
        phase: 0,
    }];
    let rows_with_glyphs: Vec<DagTableRow<'_>> = layout_res
        .rows
        .iter()
        .enumerate()
        .map(|(index, layout)| DagTableRow {
            index,
            layout,
            emphasis: RowEmphasis::Normal,
            cell_glyphs: &sample_glyph,
        })
        .collect();

    let mut scroll_state = DagTableState::new();
    let _ = scroll_state.jump_to_offset_f64(&scroll_desc, layout_res.rows.len(), 0.0);
    let before_y = scroll_desc
        .row_rect(1, scroll_state.scroll_y_f64())
        .origin
        .y;
    let before_out = emit_dag_table(
        778,
        &scroll_desc,
        &scroll_state,
        layout_res.rows.len(),
        layout_res.max_lanes,
        &rows_with_glyphs,
        &[],
        ControlState::default(),
    );

    let delta_y = 13.5_f64;
    let _ = scroll_state.scroll_by_f64(&scroll_desc, layout_res.rows.len(), delta_y);
    let after_y = scroll_desc
        .row_rect(1, scroll_state.scroll_y_f64())
        .origin
        .y;
    assert!(
        (f64::from(before_y - after_y) - delta_y).abs() < 1e-3,
        "row 1 screen Y delta mismatch: before={before_y}, after={after_y}, expected delta={delta_y}"
    );

    let after_out = emit_dag_table(
        778,
        &scroll_desc,
        &scroll_state,
        layout_res.rows.len(),
        layout_res.max_lanes,
        &rows_with_glyphs,
        &[],
        ControlState::default(),
    );

    let row1_key = dag_row_node(778, 1);
    let before_row1_hit = before_out
        .sub_hits
        .iter()
        .find(|hit| hit.node == row1_key)
        .expect("row 1 hit before scroll");
    let after_row1_hit = after_out
        .sub_hits
        .iter()
        .find(|hit| hit.node == row1_key)
        .expect("row 1 hit after scroll");
    assert!(
        (f64::from(before_row1_hit.bounds.origin.y - after_row1_hit.bounds.origin.y) - delta_y)
            .abs()
            < 1e-3,
        "row 1 hit Y delta mismatch: before={}, after={}",
        before_row1_hit.bounds.origin.y,
        after_row1_hit.bounds.origin.y
    );

    let expected_body_aabb = body.to_min_max_array();
    let body_clip_idx = after_out
        .clips
        .iter()
        .position(|clip| clip.aabb_clip == expected_body_aabb)
        .expect("expected body_rect clip node") as u32;
    let glyph_prims: Vec<_> = after_out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph)
        .collect();
    assert!(!glyph_prims.is_empty());
    for prim in glyph_prims {
        assert_eq!(prim.clip_idx, body_clip_idx);
    }
    let clipped_row_chrome_count = after_out
        .primitives
        .iter()
        .filter(|p| p.clip_idx == body_clip_idx && p.prim_type() == PrimType::RoundedRect)
        .count();
    assert!(
        clipped_row_chrome_count >= 4 * 4,
        "expected visible row chrome primitives bound to body_clip_idx, got {clipped_row_chrome_count}"
    );

    let mut row_hit_count = 0usize;
    for row_idx in 0..layout_res.rows.len() {
        let key = dag_row_node(778, row_idx);
        if let Some(hit) = after_out.sub_hits.iter().find(|h| h.node == key) {
            row_hit_count += 1;
            assert!(
                hit.bounds.origin.y >= body.origin.y && hit.bounds.origin.y >= header.max().y,
                "row {row_idx} hit intruded into header: {:?}",
                hit.bounds
            );
            assert!(
                hit.bounds.max().y <= body.max().y,
                "row {row_idx} hit overflowed body bottom: {:?}",
                hit.bounds
            );
            assert!(hit.bounds.size.y > 0.0);
        }
    }
    assert!(row_hit_count >= 4);
    let row0_hit = after_out
        .sub_hits
        .iter()
        .find(|h| h.node == dag_row_node(778, 0))
        .expect("row 0 clipped hit");
    assert!((row0_hit.bounds.origin.y - body.origin.y).abs() < 1e-3);
    assert!(row0_hit.bounds.size.y < DAG_ROW_HEIGHT_BALANCED);
}

#[test]
fn dag_table_lane_column_auto_cap_drag_resize_clipping_and_dual_density() {
    assert_eq!(
        recommended_lane_column_width(30, DagTableDensity::Balanced, 1200.0),
        DAG_LANE_COLUMN_AUTO_MAX_WIDTH
    );
    assert!(
        (recommended_lane_column_width(30, DagTableDensity::Balanced, 450.0) - 150.0).abs() < 0.01
    );

    assert_eq!(
        DagTableDensity::Balanced.row_height(),
        DAG_ROW_HEIGHT_BALANCED
    );
    assert_eq!(
        DagTableDensity::Balanced.lane_pitch(),
        DAG_LANE_PITCH_BALANCED
    );
    assert_eq!(
        DagTableDensity::Compact.row_height(),
        DAG_ROW_HEIGHT_COMPACT
    );
    assert_eq!(
        DagTableDensity::Compact.lane_pitch(),
        DAG_LANE_PITCH_COMPACT
    );

    let desc = DagTableDesc::new(
        Rect::new(0.0, 0.0, 900.0, 300.0),
        vec![ColumnSpec::new("Title", 500.0)],
        ScrollPersistence::Ephemeral,
    )
    .with_density(DagTableDensity::Compact);

    let mut state = DagTableState::new();
    let initial_w = state.lane_column_width(&desc, 20);
    assert_eq!(initial_w, DAG_LANE_COLUMN_AUTO_MAX_WIDTH);

    state.begin_lane_resize(240.0, initial_w);
    assert!(state.is_resizing_lane_column());
    assert!(state.update_lane_resize(&desc, 300.0));
    assert_eq!(state.lane_column_width(&desc, 20), 300.0);
    state.end_lane_resize();
    assert!(!state.is_resizing_lane_column());

    let layout_res = sample_dag_layout();
    let rows: Vec<DagTableRow<'_>> = layout_res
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
    let out = emit_dag_table(
        808,
        &desc,
        &state,
        rows.len(),
        layout_res.max_lanes,
        &rows,
        &[],
        ControlState::default(),
    );
    assert!(!out.clips.is_empty());
    assert!(
        out.sub_hits
            .iter()
            .any(|hit| hit.node == dag_lane_resize_node(808))
    );
    let lane_clip = out.clips[0];
    assert!((lane_clip.aabb_clip[2] - lane_clip.aabb_clip[0] - 300.0).abs() < 0.01);
}

#[test]
fn dag_table_merges_vertical_passthrough_runs_and_enforces_high_contrast_dual_encoding() {
    let mut engine = DagLayoutEngine::new();
    let p0 = [DagNodeId(1), DagNodeId(99)];
    let mut nodes_storage = Vec::new();
    nodes_storage.push((DagNodeId(0), p0.to_vec()));
    for i in 1..=8u64 {
        nodes_storage.push((DagNodeId(i), vec![DagNodeId(i + 1)]));
    }
    nodes_storage.push((DagNodeId(99), vec![]));

    for (id, parents) in &nodes_storage {
        let input = [DagInputNode::new(*id, parents)];
        engine.push_batch(&input);
    }
    let result = engine.into_result();
    let visible_rows: Vec<DagTableRow<'_>> = result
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

    let runs = merge_passthrough_runs(&visible_rows);
    let lane1_run = runs
        .iter()
        .find(|r| r.lane == LaneIndex(1))
        .expect("lane 1 should have a merged passthrough run");
    assert_eq!(lane1_run.start_row, 1);
    assert_eq!(lane1_run.end_row, 8);
    assert_eq!(runs.iter().filter(|r| r.lane == LaneIndex(1)).count(), 1);

    let base_desc = DagTableDesc::new(
        Rect::new(0.0, 0.0, 800.0, 400.0),
        vec![ColumnSpec::new("Summary", 400.0)],
        ScrollPersistence::Ephemeral,
    );
    let hc_desc = base_desc.clone().with_high_contrast(true);
    assert_eq!(base_desc.stroke_width(), DAG_STROKE_WIDTH_STANDARD);
    assert_eq!(hc_desc.stroke_width(), DAG_STROKE_WIDTH_HIGH_CONTRAST);

    let sample = sample_dag_layout();
    let sample_rows: Vec<DagTableRow<'_>> = sample
        .rows
        .iter()
        .enumerate()
        .map(|(index, layout)| DagTableRow {
            index,
            layout,
            emphasis: if index == 0 {
                RowEmphasis::Bold
            } else if index == 2 {
                RowEmphasis::Muted
            } else {
                RowEmphasis::Normal
            },
            cell_glyphs: &[],
        })
        .collect();
    let state = DagTableState::new();
    let hc_out = emit_dag_table(
        909,
        &hc_desc,
        &state,
        sample_rows.len(),
        sample.max_lanes,
        &sample_rows,
        &[],
        ControlState::default(),
    );

    assert!(
        hc_out
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Arc),
        "expected analytic Arc primitives for HollowRing/DoubleRing"
    );
    assert!(
        hc_out
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Curve),
        "expected analytic Curve primitives for curves and Diamond"
    );
    assert!(
        hc_out
            .payloads
            .iter()
            .any(|payload| (payload.line_width - DAG_STROKE_WIDTH_HIGH_CONTRAST).abs() < 0.01),
        "expected 2.5px stroke width in high-contrast payloads"
    );
}

#[test]
fn dag_table_maintains_stable_shape_across_hover_and_selection_states() {
    let desc = DagTableDesc::new(
        Rect::new(0.0, 0.0, 800.0, 320.0),
        vec![ColumnSpec::new("Summary", 400.0)],
        ScrollPersistence::Ephemeral,
    );
    let sample = sample_dag_layout();
    let ids: Vec<DagNodeId> = sample.rows.iter().map(|r| r.id).collect();
    let rows: Vec<DagTableRow<'_>> = sample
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

    let mut state = DagTableState::new();
    let idle_out = emit_dag_table(
        1001,
        &desc,
        &state,
        rows.len(),
        sample.max_lanes,
        &rows,
        &[],
        ControlState::default(),
    );

    let _ = state.set_hovered(Some(ids[1]));
    let hovered_out = emit_dag_table(
        1001,
        &desc,
        &state,
        rows.len(),
        sample.max_lanes,
        &rows,
        &[],
        ControlState::default(),
    );

    let _ = state.click_row(&ids, 2, SelectionModifiers::NONE, SelectionMode::Extended);
    let selected_out = emit_dag_table(
        1001,
        &desc,
        &state,
        rows.len(),
        sample.max_lanes,
        &rows,
        &[],
        ControlState::default(),
    );

    let _ = state.click_row(&ids, 4, SelectionModifiers::SHIFT, SelectionMode::Extended);
    let multi_out = emit_dag_table(
        1001,
        &desc,
        &state,
        rows.len(),
        sample.max_lanes,
        &rows,
        &[],
        ControlState::default(),
    );

    assert_eq!(idle_out.primitives.len(), hovered_out.primitives.len());
    assert_eq!(idle_out.primitives.len(), selected_out.primitives.len());
    assert_eq!(idle_out.primitives.len(), multi_out.primitives.len());
}

#[test]
fn dag_table_state_supports_single_and_extended_selection_and_all_six_events() {
    let ids = vec![
        DagNodeId(10),
        DagNodeId(20),
        DagNodeId(30),
        DagNodeId(40),
        DagNodeId(50),
    ];
    let mut state = DagTableState::new();

    let ev1 = state.click_row(&ids, 1, SelectionModifiers::NONE, SelectionMode::Extended);
    assert_eq!(
        ev1,
        vec![
            DagTableEvent::RowClicked {
                row_index: 1,
                node_id: DagNodeId(20),
            },
            DagTableEvent::SelectionChanged {
                selected: vec![DagNodeId(20)],
                focused: Some(DagNodeId(20)),
            },
        ]
    );

    let ev2 = state.click_row(
        &ids,
        3,
        SelectionModifiers::PRIMARY,
        SelectionMode::Extended,
    );
    assert_eq!(
        ev2.last(),
        Some(&DagTableEvent::SelectionChanged {
            selected: vec![DagNodeId(20), DagNodeId(40)],
            focused: Some(DagNodeId(40)),
        })
    );

    let ev3 = state.click_row(&ids, 1, SelectionModifiers::SHIFT, SelectionMode::Extended);
    assert_eq!(
        ev3.last(),
        Some(&DagTableEvent::SelectionChanged {
            selected: vec![DagNodeId(20), DagNodeId(30), DagNodeId(40)],
            focused: Some(DagNodeId(20)),
        })
    );

    let ev4 = state.move_focus(&ids, 1, true, SelectionMode::Extended);
    assert_eq!(
        ev4,
        vec![DagTableEvent::SelectionChanged {
            selected: vec![DagNodeId(30), DagNodeId(40)],
            focused: Some(DagNodeId(30)),
        }]
    );

    let ev_single = state.click_row(&ids, 4, SelectionModifiers::PRIMARY, SelectionMode::Single);
    assert_eq!(
        ev_single.last(),
        Some(&DagTableEvent::SelectionChanged {
            selected: vec![DagNodeId(50)],
            focused: Some(DagNodeId(50)),
        })
    );

    let ev_dbl = state.double_click_row(&ids, 2);
    assert_eq!(
        ev_dbl,
        Some(DagTableEvent::RowDoubleClicked {
            row_index: 2,
            node_id: DagNodeId(30),
        })
    );

    let ev_ctx = state.context_menu_row(&ids, 0, Vec2::new(120.0, 48.0), SelectionMode::Extended);
    assert_eq!(
        ev_ctx.last(),
        Some(&DagTableEvent::RowContextMenuRequested {
            row_index: 0,
            node_id: DagNodeId(10),
            position: Vec2::new(120.0, 48.0),
        })
    );

    assert_eq!(
        state.set_hovered(Some(DagNodeId(30))),
        Some(DagTableEvent::RowHoverChanged {
            hovered: Some(DagNodeId(30)),
        })
    );
    assert_eq!(state.set_hovered(Some(DagNodeId(30))), None);

    let desc = DagTableDesc::new(
        Rect::new(0.0, 0.0, 600.0, 192.0),
        vec![ColumnSpec::new("Summary", 400.0)],
        ScrollPersistence::Ephemeral,
    )
    .with_near_end_threshold_rows(10);
    let near_end = state.scroll_by_f64(&desc, 100, 3200.0);
    assert!(matches!(
        near_end,
        Some(DagTableEvent::ScrollNearEnd {
            total_rows: 100,
            remaining_rows,
            ..
        }) if remaining_rows <= 10
    ));
    assert_eq!(state.scroll_by_f64(&desc, 100, 32.0), None);
}

#[test]
fn row_emphasis_exposes_distinct_visual_semantics_and_reexports_are_domain_agnostic() {
    assert!(RowEmphasis::Bold.is_bold());
    assert!(!RowEmphasis::Normal.is_bold());
    assert!(!RowEmphasis::Muted.is_bold());
    assert_eq!(RowEmphasis::Normal.text_token(), Token::TEXT_PRIMARY);
    assert_eq!(RowEmphasis::Bold.text_token(), Token::TEXT_PRIMARY);
    assert_eq!(RowEmphasis::Muted.text_token(), Token::TEXT_SECONDARY);
    assert!(RowEmphasis::Muted.text_opacity() < RowEmphasis::Normal.text_opacity());

    let jump = DagEdgeSegment::TruncatedJump {
        lane: LaneIndex(0),
        color: LaneColorSlot(0),
        span_rows: 42,
        style: EdgeStyle::Dashed,
    };
    assert_eq!(jump.z_order(), 4);
}

#[test]
fn dag_table_transparent_background_omits_solid_base_and_falls_back_in_high_contrast() {
    let sample = sample_dag_layout();
    let rows: Vec<DagTableRow<'_>> = sample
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
    let state = DagTableState::new();
    let solid_desc = DagTableDesc::new(
        Rect::new(0.0, 0.0, 800.0, 320.0),
        vec![ColumnSpec::new("Summary", 400.0)],
        ScrollPersistence::Ephemeral,
    );
    assert!(!solid_desc.transparent_background);

    let transparent_desc = solid_desc.clone().with_transparent_background(true);
    let trans_out = emit_dag_table(
        2001,
        &transparent_desc,
        &state,
        rows.len(),
        sample.max_lanes,
        &rows,
        &[],
        ControlState::default(),
    );
    assert!(
        trans_out
            .surfaces
            .iter()
            .all(|s| s.surface_override != Some(SurfaceOverride::Style(SurfaceStyle::Solid))),
        "transparent mode must not emit SurfaceStyle::Solid override"
    );
    assert!(
        trans_out
            .surfaces
            .iter()
            .any(|s| s.surface_override == Some(SurfaceOverride::Style(SurfaceStyle::Translucent))),
        "transparent mode should emit SurfaceStyle::Translucent override"
    );
    let solid_out = emit_dag_table(
        2001,
        &solid_desc,
        &state,
        rows.len(),
        sample.max_lanes,
        &rows,
        &[],
        ControlState::default(),
    );
    assert!(
        trans_out.primitives.len() + 1 + rows.len() <= solid_out.primitives.len(),
        "transparent mode should omit full-rect surface and per-row opaque base fills"
    );

    assert!(
        trans_out
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::CHROME_SURFACE.raw())),
        "transparent mode header should use Token::CHROME_SURFACE"
    );

    let hc_trans_desc = transparent_desc.with_high_contrast(true);
    let hc_trans_out = emit_dag_table(
        2001,
        &hc_trans_desc,
        &state,
        rows.len(),
        sample.max_lanes,
        &rows,
        &[],
        ControlState::default(),
    );
    assert!(
        hc_trans_out
            .surfaces
            .iter()
            .any(|s| s.surface_override == Some(SurfaceOverride::Style(SurfaceStyle::Solid))),
        "high-contrast mode must force fallback to SurfaceStyle::Solid"
    );
    assert_eq!(hc_trans_out.primitives.len(), solid_out.primitives.len());
}

#[test]
fn merge_passthrough_runs_into_matches_allocating_version_and_reuses_scratch() {
    let sample = sample_dag_layout();
    let rows: Vec<DagTableRow<'_>> = sample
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

    let expected = merge_passthrough_runs(&rows);
    let mut scratch = DagPassthroughScratch::new();
    let mut actual = Vec::new();
    merge_passthrough_runs_into(&rows, &mut scratch, &mut actual);
    assert_eq!(actual, expected);

    let sub = &rows[1..rows.len().min(4)];
    let expected_sub = merge_passthrough_runs(sub);
    merge_passthrough_runs_into(sub, &mut scratch, &mut actual);
    assert_eq!(actual, expected_sub);

    merge_passthrough_runs_into(&[], &mut scratch, &mut actual);
    assert!(actual.is_empty());
}
