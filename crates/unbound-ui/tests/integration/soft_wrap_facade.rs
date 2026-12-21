//! `unbound-ui` 顶层软换行原语公开重导出与可见性集成测试（#1310）。

use unbound_ui::widgets::{
    SOFT_WRAP_SAFETY_MARGIN_COLS, SoftWrapLayout, SoftWrapMode, SoftWrapStrategy, VirtualImeWrap,
    VisualCursorPos, VisualSubLine, compute_code_editor_text_view_width,
    compute_code_editor_wrap_max_cols, compute_soft_wrap_max_cols, grapheme_display_cols,
    subline_visual_cols_up_to, wrap_line_bytes, wrap_line_str,
};

#[test]
fn facade_reexports_soft_wrap_modes_and_width_primitives() {
    assert_eq!(SOFT_WRAP_SAFETY_MARGIN_COLS, 2);
    assert_eq!(SoftWrapMode::default(), SoftWrapMode::Off);
    assert!(!SoftWrapMode::Off.is_enabled());
    assert_eq!(SoftWrapMode::Off.strategy(), None);

    assert!(SoftWrapMode::Grapheme.is_enabled());
    assert_eq!(
        SoftWrapMode::Grapheme.strategy(),
        Some(SoftWrapStrategy::Grapheme)
    );
    assert!(SoftWrapMode::Word.is_enabled());
    assert_eq!(SoftWrapMode::Word.strategy(), Some(SoftWrapStrategy::Word));

    assert_eq!(compute_soft_wrap_max_cols(100.0, 10.0), 8);
    let view_w = compute_code_editor_text_view_width(400.0, 3, 14.0, 1.0);
    let max_cols = compute_code_editor_wrap_max_cols(400.0, 3, 14.0, 1.0);
    assert!(view_w > 0.0);
    assert!(max_cols >= 1);
}

#[test]
fn facade_reexports_soft_wrap_line_and_layout_primitives() {
    let line = "alpha beta";
    let word_subs: Vec<VisualSubLine> = wrap_line_str(line, 6, 4, SoftWrapStrategy::Word);
    assert_eq!(word_subs.len(), 2);
    assert_eq!(
        line.get(word_subs[0].byte_start..word_subs[0].byte_end),
        Some("alpha ")
    );
    assert_eq!(
        line.get(word_subs[1].byte_start..word_subs[1].byte_end),
        Some("beta")
    );

    let byte_subs: Vec<VisualSubLine> =
        wrap_line_bytes(b"hello world", 6, 4, SoftWrapStrategy::Grapheme);
    assert_eq!(byte_subs.len(), 2);

    assert_eq!(grapheme_display_cols("\u{4E2D}", 0, 4), 2);
    assert_eq!(subline_visual_cols_up_to("ab", 2, 4), 2);

    let layout = SoftWrapLayout::new(line, 6, SoftWrapStrategy::Word);
    assert_eq!(layout.logical_line_count(), 1);
    assert_eq!(layout.total_visual_lines(), 2);

    let pos: VisualCursorPos = layout
        .logical_col_to_visual_pos(0, line, 7, false)
        .expect("logical position should map to visual position");
    assert_eq!(pos.visual_row, 1);
    assert_eq!(pos.sub_line_idx, 1);

    let ime: VirtualImeWrap = layout.wrap_virtual_line(line, 6, "xyz", Some((3, 3)));
    assert_eq!(ime.combined, "alpha xyzbeta");
    assert!(!ime.sub_lines.is_empty());
}
