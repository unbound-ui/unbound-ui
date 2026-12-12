//! 七类文本/代码/富文本控件局部缩放、行高派生、终端滚动上限与 Markdown 折行高度回归测试。

use unbound_math::Rect;
use unbound_widgets::{
    BlockKind, CodeBlockDesc, CodeEditorDesc, HexDataSource, HexViewDesc, HexViewLayout,
    MarkdownBlock, MarkdownInline, MarkdownTextBlockDesc, MarkdownTextBlockState, RichBlock,
    RichDocument, RichTextDesc, TerminalViewDesc, TerminalViewState, TextAreaDesc, TextAreaState,
    WIDGET_ZOOM_MAX, WIDGET_ZOOM_MIN, sanitize_widget_zoom,
};

fn assert_approx(actual: f32, expected: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= 1e-3,
        "{label}: expected {expected:.4}, got {actual:.4}"
    );
}

#[test]
fn sanitize_widget_zoom_clamps_and_handles_non_finite() {
    assert_approx(sanitize_widget_zoom(1.0), 1.0, "default 1.0");
    assert_approx(sanitize_widget_zoom(f32::NAN), 1.0, "NaN fallback");
    assert_approx(sanitize_widget_zoom(f32::INFINITY), 1.0, "+inf fallback");
    assert_approx(
        sanitize_widget_zoom(f32::NEG_INFINITY),
        1.0,
        "-inf fallback",
    );
    assert_approx(
        sanitize_widget_zoom(0.1),
        WIDGET_ZOOM_MIN,
        "below min clamp",
    );
    assert_approx(
        sanitize_widget_zoom(-3.0),
        WIDGET_ZOOM_MIN,
        "negative clamp",
    );
    assert_approx(
        sanitize_widget_zoom(5.0),
        WIDGET_ZOOM_MAX,
        "above max clamp",
    );
    assert_approx(sanitize_widget_zoom(2.25), 2.25, "in-range preserved");
}

#[test]
fn code_editor_zoom_clamp_geometry_and_line_height_derivation() {
    let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    let base = CodeEditorDesc::new(rect, 100, 0);
    assert_approx(base.effective_zoom(), 1.0, "CodeEditor default zoom");

    // 非有限值回退 1.0，越界钳制 0.5..=3.0。
    assert_approx(
        CodeEditorDesc::new(rect, 100, 0)
            .with_zoom(f32::NAN)
            .effective_zoom(),
        1.0,
        "CodeEditor NaN",
    );
    assert_approx(
        CodeEditorDesc::new(rect, 100, 0)
            .with_zoom(f32::INFINITY)
            .effective_zoom(),
        1.0,
        "CodeEditor +inf",
    );
    assert_approx(
        CodeEditorDesc::new(rect, 100, 0)
            .with_zoom(f32::NEG_INFINITY)
            .effective_zoom(),
        1.0,
        "CodeEditor -inf",
    );
    assert_approx(
        CodeEditorDesc::new(rect, 100, 0)
            .with_zoom(0.2)
            .effective_zoom(),
        0.5,
        "CodeEditor min clamp",
    );
    assert_approx(
        CodeEditorDesc::new(rect, 100, 0)
            .with_zoom(4.5)
            .effective_zoom(),
        3.0,
        "CodeEditor max clamp",
    );

    // 2.0x 放大后字号、行高、padding、gutter、radius 等比增长且无行重叠。
    let zoomed = CodeEditorDesc::new(rect, 100, 0).with_zoom(2.0);
    assert_approx(
        zoomed.effective_font_size(),
        base.effective_font_size() * 2.0,
        "CodeEditor font_size 2x",
    );
    assert_approx(
        zoomed.effective_line_height_unclamped(),
        base.effective_line_height_unclamped() * 2.0,
        "CodeEditor line_height 2x",
    );
    assert!(
        zoomed.effective_line_height_unclamped() > zoomed.effective_font_size(),
        "CodeEditor line_height must exceed font_size at 2x"
    );
    assert_approx(
        zoomed.effective_padding_y(),
        base.effective_padding_y() * 2.0,
        "CodeEditor padding_y 2x",
    );
    assert_approx(
        zoomed.effective_text_gap_x(),
        base.effective_text_gap_x() * 2.0,
        "CodeEditor text_gap_x 2x",
    );
    assert_approx(
        zoomed.effective_border_radius(),
        base.effective_border_radius() * 2.0,
        "CodeEditor radius 2x",
    );
    assert!(
        zoomed.effective_gutter_width(rect.width(), 500)
            > base.effective_gutter_width(rect.width(), 500) * 1.5,
        "CodeEditor gutter width must grow proportionally at 2x"
    );

    // with_font_size(24.0) 自动派生 line_height > 24.0；显式 with_line_height(36.0) 保留显式值。
    let auto_lh = CodeEditorDesc::new(rect, 100, 0).with_font_size(24.0);
    assert!(
        auto_lh.line_height > 24.0 && auto_lh.effective_line_height_unclamped() > 24.0,
        "CodeEditor auto line_height must exceed 24.0, got {}",
        auto_lh.line_height
    );
    let explicit_lh = CodeEditorDesc::new(rect, 100, 0)
        .with_font_size(24.0)
        .with_line_height(36.0);
    assert_approx(
        explicit_lh.line_height,
        36.0,
        "CodeEditor explicit line_height",
    );
    let explicit_first = CodeEditorDesc::new(rect, 100, 0)
        .with_line_height(36.0)
        .with_font_size(24.0);
    assert_approx(
        explicit_first.line_height,
        36.0,
        "CodeEditor explicit line_height preserved after with_font_size",
    );
}

#[test]
fn code_block_zoom_clamp_geometry_and_line_height_derivation() {
    let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    let base = CodeBlockDesc::new(rect, "let a = 1;\nlet b = 2;", "rust");
    assert_approx(base.effective_zoom(), 1.0, "CodeBlock default zoom");
    assert_approx(
        CodeBlockDesc::new(rect, "x", "rust")
            .with_zoom(f32::NAN)
            .effective_zoom(),
        1.0,
        "CodeBlock NaN",
    );
    assert_approx(
        CodeBlockDesc::new(rect, "x", "rust")
            .with_zoom(f32::INFINITY)
            .effective_zoom(),
        1.0,
        "CodeBlock +inf",
    );
    assert_approx(
        CodeBlockDesc::new(rect, "x", "rust")
            .with_zoom(f32::NEG_INFINITY)
            .effective_zoom(),
        1.0,
        "CodeBlock -inf",
    );
    assert_approx(
        CodeBlockDesc::new(rect, "x", "rust")
            .with_zoom(0.1)
            .effective_zoom(),
        0.5,
        "CodeBlock min clamp",
    );
    assert_approx(
        CodeBlockDesc::new(rect, "x", "rust")
            .with_zoom(9.0)
            .effective_zoom(),
        3.0,
        "CodeBlock max clamp",
    );

    let zoomed = CodeBlockDesc::new(rect, "let a = 1;\nlet b = 2;", "rust").with_zoom(2.0);
    assert_approx(
        zoomed.effective_font_size(),
        base.effective_font_size() * 2.0,
        "CodeBlock font_size 2x",
    );
    assert_approx(
        zoomed.effective_line_height(),
        base.effective_line_height() * 2.0,
        "CodeBlock line_height 2x",
    );
    assert!(zoomed.effective_line_height() > zoomed.effective_font_size());
    assert_approx(
        zoomed.effective_padding_x(),
        base.effective_padding_x() * 2.0,
        "CodeBlock padding_x 2x",
    );
    assert_approx(
        zoomed.gutter_width(),
        base.gutter_width() * 2.0,
        "CodeBlock gutter_width 2x",
    );
    assert_approx(
        zoomed.effective_radius(),
        base.effective_radius() * 2.0,
        "CodeBlock radius 2x",
    );

    let auto_lh = CodeBlockDesc::new(rect, "x", "rust").with_font_size(24.0);
    assert!(auto_lh.line_height > 24.0 && auto_lh.effective_line_height() > 24.0);
    let explicit_lh = CodeBlockDesc::new(rect, "x", "rust")
        .with_font_size(24.0)
        .with_line_height(36.0);
    assert_approx(
        explicit_lh.line_height,
        36.0,
        "CodeBlock explicit line_height",
    );
    let explicit_first = CodeBlockDesc::new(rect, "x", "rust")
        .with_line_height(36.0)
        .with_font_size(24.0);
    assert_approx(
        explicit_first.line_height,
        36.0,
        "CodeBlock explicit line_height preserved",
    );
}

#[test]
fn terminal_view_zoom_line_height_and_scroll_by_follow_tail() {
    let rect = Rect::new(0.0, 0.0, 800.0, 400.0);
    let base = TerminalViewDesc::new(rect);
    assert_approx(base.effective_zoom(), 1.0, "TerminalView default zoom");
    assert_approx(
        TerminalViewDesc::new(rect)
            .with_zoom(f32::NAN)
            .effective_zoom(),
        1.0,
        "TerminalView NaN",
    );
    assert_approx(
        TerminalViewDesc::new(rect)
            .with_zoom(f32::INFINITY)
            .effective_zoom(),
        1.0,
        "TerminalView +inf",
    );
    assert_approx(
        TerminalViewDesc::new(rect)
            .with_zoom(f32::NEG_INFINITY)
            .effective_zoom(),
        1.0,
        "TerminalView -inf",
    );
    assert_approx(
        TerminalViewDesc::new(rect).with_zoom(0.25).effective_zoom(),
        0.5,
        "TerminalView min clamp",
    );
    assert_approx(
        TerminalViewDesc::new(rect).with_zoom(4.0).effective_zoom(),
        3.0,
        "TerminalView max clamp",
    );

    let zoomed = TerminalViewDesc::new(rect).with_zoom(2.0);
    assert_approx(
        zoomed.effective_font_size(),
        base.effective_font_size() * 2.0,
        "TerminalView font_size 2x",
    );
    assert_approx(
        zoomed.effective_line_height(rect),
        base.effective_line_height(rect) * 2.0,
        "TerminalView line_height 2x",
    );
    assert!(zoomed.effective_line_height(rect) > zoomed.effective_font_size());
    assert_approx(
        zoomed.effective_vertical_padding(),
        base.effective_vertical_padding() * 2.0,
        "TerminalView vertical_padding 2x",
    );
    assert_approx(
        zoomed.effective_horizontal_padding(),
        base.effective_horizontal_padding() * 2.0,
        "TerminalView horizontal_padding 2x",
    );
    assert_approx(
        zoomed.effective_radius(),
        base.effective_radius() * 2.0,
        "TerminalView radius 2x",
    );
    assert!(
        zoomed.effective_gutter_width(rect) > base.effective_gutter_width(rect) * 1.5,
        "TerminalView gutter must grow proportionally at 2x"
    );

    let auto_lh = TerminalViewDesc::new(rect).with_font_size(24.0);
    assert!(auto_lh.line_height > 24.0 && auto_lh.effective_line_height(rect) > 24.0);
    let explicit_lh = TerminalViewDesc::new(rect)
        .with_font_size(24.0)
        .with_line_height(36.0);
    assert_approx(
        explicit_lh.line_height,
        36.0,
        "TerminalView explicit line_height",
    );
    let explicit_first = TerminalViewDesc::new(rect)
        .with_line_height(36.0)
        .with_font_size(24.0);
    assert_approx(
        explicit_first.line_height,
        36.0,
        "TerminalView explicit line_height preserved",
    );

    // 验证 TerminalViewState::scroll_by 在 2.0x 下按实际行高计算滚动上限与贴底判定（不与旧硬编码 20.0 漂移）。
    let total_lines = 50usize;
    let viewport_h = 400.0_f32;
    let lh_1x = base.effective_line_height(rect);
    let lh_2x = zoomed.effective_line_height(rect);
    assert_approx(lh_2x, lh_1x * 2.0, "TerminalView 2x line height");

    let mut st_1x = TerminalViewState::new();
    st_1x.scroll_by(10_000.0, total_lines, lh_1x, viewport_h);
    assert!(
        st_1x.follow_tail_active,
        "1x scrolled to bottom must follow tail"
    );

    let mut st_2x = TerminalViewState::new();
    st_2x.scroll_by(10_000.0, total_lines, lh_2x, viewport_h);
    assert!(
        st_2x.follow_tail_active,
        "2x scrolled to bottom must follow tail"
    );
    // 2.0x 下总内容高度约 50 * 40 + 2 * pad_2x = 2000+，远高于 1.0x 的 ~1000，滚动上限必须远大于 1.0x。
    assert!(
        st_2x.scroll_y > st_1x.scroll_y + 900.0,
        "2x max scroll ({:.2}) must reflect zoomed line height rather than hardcoded 20px (1x={:.2})",
        st_2x.scroll_y,
        st_1x.scroll_y
    );

    // 向上滚离底部超过半行高，follow_tail_active 必须变为 false。
    st_2x.scroll_by(-(lh_2x * 2.0), total_lines, lh_2x, viewport_h);
    assert!(
        !st_2x.follow_tail_active,
        "scrolling up away from bottom at 2x must disengage follow_tail_active"
    );
    // 再滚回底部，follow_tail_active 恢复为 true。
    st_2x.scroll_by(lh_2x * 3.0, total_lines, lh_2x, viewport_h);
    assert!(
        st_2x.follow_tail_active,
        "scrolling back to bottom at 2x must re-engage follow_tail_active"
    );
}

#[test]
fn hex_view_zoom_clamp_geometry_and_line_height_derivation() {
    let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    let data = HexDataSource::Bytes(std::sync::Arc::from(vec![0xABu8; 256]));
    let base = HexViewDesc::new(rect, data.clone());
    assert_approx(base.effective_zoom(), 1.0, "HexView default zoom");
    assert_approx(
        HexViewDesc::new(rect, data.clone())
            .with_zoom(f32::NAN)
            .effective_zoom(),
        1.0,
        "HexView NaN",
    );
    assert_approx(
        HexViewDesc::new(rect, data.clone())
            .with_zoom(f32::INFINITY)
            .effective_zoom(),
        1.0,
        "HexView +inf",
    );
    assert_approx(
        HexViewDesc::new(rect, data.clone())
            .with_zoom(f32::NEG_INFINITY)
            .effective_zoom(),
        1.0,
        "HexView -inf",
    );
    assert_approx(
        HexViewDesc::new(rect, data.clone())
            .with_zoom(0.1)
            .effective_zoom(),
        0.5,
        "HexView min clamp",
    );
    assert_approx(
        HexViewDesc::new(rect, data.clone())
            .with_zoom(5.0)
            .effective_zoom(),
        3.0,
        "HexView max clamp",
    );

    let zoomed = HexViewDesc::new(rect, data.clone()).with_zoom(2.0);
    assert_approx(
        zoomed.effective_font_size(),
        base.effective_font_size() * 2.0,
        "HexView font_size 2x",
    );
    assert_approx(
        zoomed.effective_line_height(),
        base.effective_line_height() * 2.0,
        "HexView line_height 2x",
    );
    assert!(zoomed.effective_line_height() > zoomed.effective_font_size());
    assert_approx(
        zoomed.effective_padding_x(),
        base.effective_padding_x() * 2.0,
        "HexView padding_x 2x",
    );
    assert_approx(
        zoomed.effective_padding_y(),
        base.effective_padding_y() * 2.0,
        "HexView padding_y 2x",
    );
    assert_approx(
        zoomed.effective_radius(),
        base.effective_radius() * 2.0,
        "HexView radius 2x",
    );
    let base_layout = HexViewLayout::compute(&base);
    let zoomed_layout = HexViewLayout::compute(&zoomed);
    assert!(
        zoomed_layout.gutter_w > base_layout.gutter_w * 1.5,
        "HexView gutter must grow at 2x: base={:.2}, zoomed={:.2}",
        base_layout.gutter_w,
        zoomed_layout.gutter_w
    );

    let auto_lh = HexViewDesc::new(rect, data.clone()).with_font_size(24.0);
    assert!(auto_lh.line_height > 24.0 && auto_lh.effective_line_height() > 24.0);
    let explicit_lh = HexViewDesc::new(rect, data.clone())
        .with_font_size(24.0)
        .with_line_height(36.0);
    assert_approx(
        explicit_lh.line_height,
        36.0,
        "HexView explicit line_height",
    );
    let explicit_first = HexViewDesc::new(rect, data)
        .with_line_height(36.0)
        .with_font_size(24.0);
    assert_approx(
        explicit_first.line_height,
        36.0,
        "HexView explicit line_height preserved",
    );
}

#[test]
fn text_area_zoom_clamp_padding_radius_and_content_height() {
    let rect = Rect::new(0.0, 0.0, 400.0, 300.0);
    let base = TextAreaDesc::new(rect);
    assert_approx(base.effective_zoom(), 1.0, "TextArea default zoom");
    assert_approx(
        TextAreaDesc::new(rect).with_zoom(f32::NAN).effective_zoom(),
        1.0,
        "TextArea NaN",
    );
    assert_approx(
        TextAreaDesc::new(rect)
            .with_zoom(f32::INFINITY)
            .effective_zoom(),
        1.0,
        "TextArea +inf",
    );
    assert_approx(
        TextAreaDesc::new(rect)
            .with_zoom(f32::NEG_INFINITY)
            .effective_zoom(),
        1.0,
        "TextArea -inf",
    );
    assert_approx(
        TextAreaDesc::new(rect).with_zoom(0.1).effective_zoom(),
        0.5,
        "TextArea min clamp",
    );
    assert_approx(
        TextAreaDesc::new(rect).with_zoom(6.0).effective_zoom(),
        3.0,
        "TextArea max clamp",
    );

    let zoomed = TextAreaDesc::new(rect).with_zoom(2.0);
    assert_approx(
        zoomed.effective_line_height(),
        base.effective_line_height() * 2.0,
        "TextArea line_height 2x",
    );
    assert_approx(
        zoomed.effective_radius(),
        base.effective_radius() * 2.0,
        "TextArea radius 2x",
    );
    let (bl, bt, br, bb) = base.effective_padding();
    let (zl, zt, zr, zb) = zoomed.effective_padding();
    assert_approx(zl, bl * 2.0, "TextArea pad left 2x");
    assert_approx(zt, bt * 2.0, "TextArea pad top 2x");
    assert_approx(zr, br * 2.0, "TextArea pad right 2x");
    assert_approx(zb, bb * 2.0, "TextArea pad bottom 2x");

    let state = TextAreaState::with_text("line1\nline2\nline3");
    assert_approx(
        state.effective_content_height(&zoomed),
        state.effective_content_height(&base) * 2.0,
        "TextArea effective_content_height 2x",
    );
}

#[test]
fn markdown_text_block_zoom_clamp_and_width_aware_estimated_height() {
    let rect = Rect::new(0.0, 0.0, 480.0, 1200.0);
    let base = MarkdownTextBlockDesc::new(rect);
    assert_approx(base.effective_zoom(), 1.0, "Markdown default zoom");
    assert_approx(
        MarkdownTextBlockDesc::new(rect)
            .with_zoom(f32::NAN)
            .effective_zoom(),
        1.0,
        "Markdown NaN",
    );
    assert_approx(
        MarkdownTextBlockDesc::new(rect)
            .with_zoom(f32::INFINITY)
            .effective_zoom(),
        1.0,
        "Markdown +inf",
    );
    assert_approx(
        MarkdownTextBlockDesc::new(rect)
            .with_zoom(f32::NEG_INFINITY)
            .effective_zoom(),
        1.0,
        "Markdown -inf",
    );
    assert_approx(
        MarkdownTextBlockDesc::new(rect)
            .with_zoom(0.2)
            .effective_zoom(),
        0.5,
        "Markdown min clamp",
    );
    assert_approx(
        MarkdownTextBlockDesc::new(rect)
            .with_zoom(4.0)
            .effective_zoom(),
        3.0,
        "Markdown max clamp",
    );

    let zoomed = MarkdownTextBlockDesc::new(rect).with_zoom(2.0);
    assert_approx(
        zoomed.effective_font_size(),
        base.effective_font_size() * 2.0,
        "Markdown font_size 2x",
    );
    assert_approx(
        zoomed.effective_line_height(),
        base.effective_line_height() * 2.0,
        "Markdown line_height 2x",
    );
    assert!(zoomed.effective_line_height() > zoomed.effective_font_size());
    assert_approx(
        zoomed.effective_block_gap(),
        base.effective_block_gap() * 2.0,
        "Markdown block_gap 2x",
    );
    assert_approx(
        zoomed.effective_indent(),
        base.effective_indent() * 2.0,
        "Markdown indent 2x",
    );
    assert_approx(
        zoomed.effective_block_radius(),
        base.effective_block_radius() * 2.0,
        "Markdown radius 2x",
    );

    // MarkdownBlock::estimated_height_for_width 随 zoom 增大且在窄宽度下因折行给出更高估算高度。
    let long_para = MarkdownBlock::Paragraph {
        inlines: vec![MarkdownInline::Text(
            "A sufficiently long markdown paragraph that must wrap onto multiple lines when placed inside a narrow container width.".to_owned(),
        )],
    };
    let h_wide_1x = long_para.estimated_height_for_width(base.effective_line_height(), 1.0, 1200.0);
    let h_narrow_1x =
        long_para.estimated_height_for_width(base.effective_line_height(), 1.0, 160.0);
    let h_narrow_2x =
        long_para.estimated_height_for_width(zoomed.effective_line_height(), 2.0, 160.0);
    assert!(
        h_narrow_1x > h_wide_1x,
        "narrow width ({h_narrow_1x:.2}) must estimate higher than wide width ({h_wide_1x:.2})"
    );
    assert!(
        h_narrow_2x > h_narrow_1x * 2.0,
        "2x zoom in narrow container ({h_narrow_2x:.2}) must grow more than 2x due to extra wrapping (1x={h_narrow_1x:.2})"
    );

    // 验证整体 layout 在 2.0x 下无相邻块重叠且内容总高严格增大。
    let state = MarkdownTextBlockState::from_markdown(
        "# Heading Title\n\nLong paragraph text for layout check under zoom scaling.\n\n> Quoted block\n\n- First item\n- Second item\n\n```rust\nlet x = 42;\n```",
    );
    let layout_1x = base.layout(&state);
    let layout_2x = zoomed.layout(&state);
    assert!(layout_2x.content_height > layout_1x.content_height * 1.8);
    for pair in layout_2x.block_rects.windows(2) {
        assert!(
            pair[0].origin.y + pair[0].size.y <= pair[1].origin.y + 0.5,
            "Markdown 2x blocks overlapped: {:?} vs {:?}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn rich_text_zoom_clamp_geometry_and_block_spacing() {
    let rect = Rect::new(0.0, 0.0, 500.0, 800.0);
    let base = RichTextDesc::new(rect);
    assert_approx(base.effective_zoom(), 1.0, "RichText default zoom");
    assert_approx(
        RichTextDesc::new(rect).with_zoom(f32::NAN).effective_zoom(),
        1.0,
        "RichText NaN",
    );
    assert_approx(
        RichTextDesc::new(rect)
            .with_zoom(f32::INFINITY)
            .effective_zoom(),
        1.0,
        "RichText +inf",
    );
    assert_approx(
        RichTextDesc::new(rect)
            .with_zoom(f32::NEG_INFINITY)
            .effective_zoom(),
        1.0,
        "RichText -inf",
    );
    assert_approx(
        RichTextDesc::new(rect).with_zoom(0.1).effective_zoom(),
        0.5,
        "RichText min clamp",
    );
    assert_approx(
        RichTextDesc::new(rect).with_zoom(7.0).effective_zoom(),
        3.0,
        "RichText max clamp",
    );

    let zoomed = RichTextDesc::new(rect).with_zoom(2.0);
    assert_approx(
        zoomed.effective_font_size(),
        base.effective_font_size() * 2.0,
        "RichText font_size 2x",
    );
    assert_approx(
        zoomed.effective_gap(),
        base.effective_gap() * 2.0,
        "RichText gap 2x",
    );
    assert_approx(
        zoomed.effective_indent(),
        base.effective_indent() * 2.0,
        "RichText indent 2x",
    );
    assert_approx(
        zoomed.effective_block_radius(),
        base.effective_block_radius() * 2.0,
        "RichText radius 2x",
    );
    assert!(
        zoomed.line_height_for_block(BlockKind::Paragraph) > zoomed.effective_font_size(),
        "RichText paragraph line height must exceed font size at 2x"
    );

    let doc = RichDocument {
        blocks: vec![
            RichBlock {
                kind: BlockKind::Heading(1),
                text: "Title".to_owned(),
                spans: Vec::new(),
            },
            RichBlock {
                kind: BlockKind::Quote,
                text: "Quote".to_owned(),
                spans: Vec::new(),
            },
            RichBlock {
                kind: BlockKind::Bullet,
                text: "Bullet".to_owned(),
                spans: Vec::new(),
            },
        ],
    };
    let h_1x: Vec<f32> = doc
        .blocks
        .iter()
        .map(|b| base.line_height_for_block(b.kind))
        .collect();
    let h_2x: Vec<f32> = doc
        .blocks
        .iter()
        .map(|b| zoomed.line_height_for_block(b.kind))
        .collect();
    let rects_1x = base.layout(&doc, &h_1x);
    let rects_2x = zoomed.layout(&doc, &h_2x);
    assert_eq!(rects_1x.len(), 3);
    assert_eq!(rects_2x.len(), 3);
    assert_approx(
        rects_2x[1].origin.x,
        base.rect.origin.x + zoomed.effective_indent(),
        "RichText quote indent at 2x",
    );
    for pair in rects_2x.windows(2) {
        assert!(
            pair[0].origin.y + pair[0].size.y <= pair[1].origin.y + 0.5,
            "RichText 2x blocks overlapped: {:?} vs {:?}",
            pair[0],
            pair[1]
        );
    }
    let heading_style_2x = zoomed.base_style_for_block(&doc.blocks[0]);
    let heading_style_1x = base.base_style_for_block(&doc.blocks[0]);
    assert_approx(
        heading_style_2x.font_size,
        heading_style_1x.font_size * 2.0,
        "RichText heading base_style font_size 2x",
    );
}
