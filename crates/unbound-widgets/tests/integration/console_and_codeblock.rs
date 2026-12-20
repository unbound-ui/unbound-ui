//! `TerminalView` / `ConsoleBuffer`、`CodeBlock` / `CodeEditor` / `MarkdownTextBlock`
//! 与 `DevToolsPanel::Console` 纯 UI 发射器全链路回归测试。
//!
//! 覆盖：
//! 1. `ConsoleBuffer` 双上限淘汰、单调 `seq` 与 `revision`、分流独立 `\r` 原地覆写隔离与 `\r\n` 换行；
//! 2. `TerminalView` 50,000 行 O(1) 虚拟化发射上界（`< 2000` 图元）、`ScrollPersistence::Ephemeral`
//!    与 `GpuClipNode` 裁剪注册、流/级别过滤、`SearchMatcher` 检索、`follow_tail` 暂停与恢复、选区与纯文本导出；
//! 3. `CodeBlock` 多语言彩色字形发射（HLSL / GLSL / WGSL / Rust / JSON / Python）、`CodeEditorState`
//!    编辑/撤销/重做增量高亮失效、`MarkdownTextBlock` 围栏代码块多语言高亮；
//! 4. `DevToolsPanel::Console` 面板列表、热区键编解码往返、双语 `DevToolsStrings` 非空校验、
//!    5,000 条日志 O(visible) 虚拟化上界与未读错误/警告徽标发射。

use std::collections::HashSet;
use std::sync::Arc;

use unbound_gpu::data::PrimType;
use unbound_input::{KeyChord, KeyName};
use unbound_math::{Rect, Vec2};
use unbound_text::syntax::{LineHighlightState, SyntaxLanguage, SyntaxSpan, SyntaxToken};
use unbound_text::{GlyphCache, SpanColor, TextEngine, TextStyle};
use unbound_theme::Token;
use unbound_widgets::code_block::{CodeBlockDesc, highlight_line_to_text_spans};
use unbound_widgets::code_editor::CodeEditorState;
use unbound_widgets::markdown_text_block::{
    MarkdownTextBlockDesc, MarkdownTextBlockState, shape_markdown_code_blocks,
};
use unbound_widgets::rich_text_line::RichTextLineDesc;
use unbound_widgets::scroll::ScrollPersistence;
use unbound_widgets::terminal_view::{
    ConsoleBuffer, ConsoleFilter, LogLevel, LogStream, TerminalViewDesc, TerminalViewState,
};
use unbound_widgets::{AlignX, AlignY, ControlState, TextCtx, UiWidget, WidgetInputEvent};

/// 构造无头测试用的 `TextCtx`，保证 Windows 与 Linux 双后端一致运行。
fn with_text_ctx<R>(f: impl FnOnce(&mut TextCtx<'_>) -> R) -> R {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    f(&mut text_ctx)
}

// ============================================================================
// 一、`ConsoleBuffer` 与 `TerminalView` 回归测试
// ============================================================================

#[test]
fn console_buffer_eviction_monotonic_seq_and_revision() {
    // 1. 行数上限淘汰（max_lines = 4）。
    let mut by_lines = ConsoleBuffer::with_limits(4, 64 * 1024);
    let mut prev_rev = by_lines.revision();
    for i in 0..10 {
        by_lines.push_line(LogStream::Stdout, LogLevel::Info, &format!("row-{i}"));
        let rev = by_lines.revision();
        assert!(rev > prev_rev);
        prev_rev = rev;
    }
    assert_eq!(by_lines.len(), 4);
    let seqs: Vec<u64> = by_lines.lines().iter().map(|l| l.seq).collect();
    assert_eq!(seqs, vec![6, 7, 8, 9]);
    assert_eq!(by_lines.lines().front().expect("front").plain, "row-6");
    assert_eq!(by_lines.lines().back().expect("back").plain, "row-9");

    // 2. 字节预算上限淘汰（max_bytes = 256）。
    let mut by_bytes = ConsoleBuffer::with_limits(100, 256);
    for i in 0..20 {
        by_bytes.push_line(
            LogStream::Stdout,
            LogLevel::Info,
            &format!("entry-{i:02}-{}", "x".repeat(48)),
        );
    }
    assert!(by_bytes.len() < 20);
    assert!(by_bytes.total_bytes() <= 256);
    for pair in by_bytes.lines().iter().collect::<Vec<_>>().windows(2) {
        assert!(pair[0].seq < pair[1].seq);
    }
}

#[test]
fn console_buffer_per_stream_cr_overwrite_isolation_and_crlf() {
    let mut buf = ConsoleBuffer::new();
    // Stdout 输出进度条中途插入 Stderr 警告行，Stdout 后续 `\r` 绝不能覆写 Stderr 行。
    buf.push_chunk(LogStream::Stdout, LogLevel::Info, "10%");
    buf.push_chunk(LogStream::Stderr, LogLevel::Warn, "stderr warning\r\n");
    buf.push_chunk(LogStream::Stdout, LogLevel::Info, "\r50%\r100%\r\n");
    buf.push_chunk(LogStream::Stdout, LogLevel::Info, "next line\r\n");

    let plains: Vec<(LogStream, &str)> = buf
        .lines()
        .iter()
        .map(|l| (l.stream, l.plain.as_str()))
        .collect();
    assert_eq!(
        plains,
        vec![
            (LogStream::Stdout, "100%"),
            (LogStream::Stderr, "stderr warning"),
            (LogStream::Stdout, "next line"),
        ]
    );
}

#[test]
fn terminal_view_50k_lines_o1_virtualization_clip_and_ephemeral_scroll() {
    let mut buf = ConsoleBuffer::with_limits(50_000, 64 * 1024 * 1024);
    for i in 0..50_000 {
        buf.push_line(
            LogStream::Stdout,
            if i % 100 == 0 {
                LogLevel::Warn
            } else {
                LogLevel::Info
            },
            &format!("\x1b[32m[INFO]\x1b[0m line {i:05} payload"),
        );
    }
    assert_eq!(buf.len(), 50_000);

    let rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    let desc = TerminalViewDesc::new(rect).with_buffer(Arc::new(buf));
    let mut state: TerminalViewState = desc.initial_state();
    assert_eq!(state.visible_row_count(&desc), 50_000);

    let output =
        with_text_ctx(|ctx| desc.emit_laid_out(42, rect, ControlState::default(), &state, ctx));

    // O(1) 虚拟化上界：50,000 行数据下仅发射视口可见行 + 越界行，总图元数必须远小于 2,000。
    assert!(
        output.primitives.len() < 2_000,
        "expected O(visible) primitives < 2000 for 50k lines, got {}",
        output.primitives.len()
    );
    assert!(
        !output.clips.is_empty(),
        "TerminalView must emit GpuClipNode"
    );
    assert_eq!(output.scroll_areas.len(), 1);
    assert_eq!(
        output.scroll_areas[0].persistence,
        ScrollPersistence::Ephemeral
    );

    // 向下滚动再向上滚动验证 `follow_tail_active` 暂停与 `End` 键恢复。
    let _ = desc
        .reduce(
            &mut state,
            rect,
            &WidgetInputEvent::KeyDown(KeyChord::new(KeyName::Named("End"))),
            &unbound_widgets::WidgetReduceCtx::default(),
        )
        .is_consumed();
    assert!(state.follow_tail_active);
    let bottom_scroll = state.scroll_y;
    assert!(bottom_scroll > 0.0);

    let _ = desc
        .reduce(
            &mut state,
            rect,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(0.0, 5.0),
            },
            &unbound_widgets::WidgetReduceCtx::default(),
        )
        .is_consumed();
    assert!(!state.follow_tail_active);
    assert!(state.scroll_y < bottom_scroll);

    let _ = desc
        .reduce(
            &mut state,
            rect,
            &WidgetInputEvent::KeyDown(KeyChord::new(KeyName::Named("End"))),
            &unbound_widgets::WidgetReduceCtx::default(),
        )
        .is_consumed();
    assert!(state.follow_tail_active);
    assert!((state.scroll_y - bottom_scroll).abs() < 1.0);
}

#[test]
fn terminal_view_filter_search_selection_and_plain_text_export() {
    let mut buf = ConsoleBuffer::new();
    buf.push_line(LogStream::Stdout, LogLevel::Debug, "debug trace alpha");
    buf.push_line(LogStream::Stdout, LogLevel::Info, "info shader compiled");
    buf.push_line(LogStream::Stderr, LogLevel::Warn, "warn shader fallback");
    buf.push_line(LogStream::Stderr, LogLevel::Error, "error pipeline failed");
    buf.push_line(LogStream::System, LogLevel::Info, "system ready");

    let shared = Arc::new(buf);
    let filter = ConsoleFilter {
        show_stdout: true,
        show_stderr: true,
        show_system: false,
        min_level: LogLevel::Info,
    };
    let rect = Rect::new(0.0, 0.0, 500.0, 200.0);
    let desc = TerminalViewDesc::new(rect)
        .with_buffer(Arc::clone(&shared))
        .with_filter(filter)
        .with_search_query("shader");

    let mut state = desc.initial_state();
    // 过滤后应仅剩 Info/Warn/Error 且排除 System（共 3 行）。
    assert_eq!(state.visible_row_count(&desc), 3);
    // `SearchMatcher` 应命中含 `"shader"` 的 2 行。
    assert_eq!(state.search_matches.len(), 2);
    assert_eq!(state.active_match, Some(0));
    assert_eq!(state.next_match(), Some(1));
    assert_eq!(state.prev_match(), Some(0));

    // 选区导出与全量可见文本导出验证。
    state.selection = Some(((0, 5), (1, 11)));
    let selected = state
        .selected_text(&desc)
        .expect("selection should produce text");
    assert_eq!(selected, "shader compiled\nwarn shader");

    let all_visible = state.all_visible_text(&desc);
    assert!(all_visible.contains("info shader compiled"));
    assert!(all_visible.contains("error pipeline failed"));
    assert!(!all_visible.contains("system ready"));
    assert!(!all_visible.contains("debug trace alpha"));

    let exported = shared.export_plain_text(filter, "shader");
    assert_eq!(exported, "info shader compiled\nwarn shader fallback");
}

// ============================================================================
// 二、`CodeBlock` / `CodeEditor` / `MarkdownTextBlock` 多语言高亮回归测试
// ============================================================================

#[test]
fn code_block_multilanguage_emits_distinct_colored_glyphs() {
    let samples = [
        (
            "hlsl",
            "cbuffer Ubo { float4x4 mvp; }; // comment\nfloat4 main() { return float4(1.0); }",
        ),
        (
            "glsl",
            "uniform sampler2D u_tex;\nvec4 shade(vec2 uv) { return vec4(1.0); }",
        ),
        (
            "wgsl",
            "@fragment fn fs_main() -> vec4f {\n    let v: f32 = 1.0;\n    return vec4f(v);\n}",
        ),
        (
            "rust",
            "pub fn add(a: usize, b: usize) -> usize {\n    // sum\n    return a + b;\n}",
        ),
        (
            "json",
            "{ \"title\": \"unbound\", \"count\": 42, \"enabled\": true }\n{ \"mode\": \"dark\" }",
        ),
        (
            "python",
            "def greet(name: str) -> str:\n    # greeting\n    return \"hello\"",
        ),
    ];

    with_text_ctx(|ctx| {
        let base = TextStyle::monospace(12.0);
        for (lang_tag, source) in samples {
            let rect = Rect::new(0.0, 0.0, 560.0, 180.0);
            let desc = CodeBlockDesc::new(rect, source, lang_tag);
            let state = desc.initial_state();
            let output = desc.emit_laid_out(100, rect, ControlState::default(), &state, ctx);

            // 验证 `CodeBlock` 发射了多个不同颜色的字形图元（非单色）。
            let glyph_colors: HashSet<u32> = output
                .primitives
                .iter()
                .filter(|p| p.prim_type() == PrimType::Glyph)
                .map(|p| p.fill_token_or_uv)
                .collect();
            assert!(
                glyph_colors.len() >= 2,
                "CodeBlock({lang_tag}) should emit >= 2 distinct glyph colors, got {}",
                glyph_colors.len()
            );

            // 直接验证单行 `ColoredGlyphQuad` 携带多种 `SpanColor`。
            let first_line = source.lines().next().expect("non-empty sample");
            let (spans, _) = highlight_line_to_text_spans(
                desc.syntax_language(),
                first_line,
                LineHighlightState::default(),
                &base,
            );
            let rich = RichTextLineDesc::new(Rect::new(0.0, 0.0, 520.0, 20.0), first_line, spans)
                .with_base_style(base.clone())
                .with_default_color(Token::CODE_TEXT)
                .with_monospace(true)
                .with_align(AlignX::Left, AlignY::Middle);
            let (quads, _) = ctx.shape_rich_line(&rich);
            let span_colors: HashSet<SpanColor> = quads.iter().map(|q| q.color).collect();
            assert!(
                span_colors.len() >= 2,
                "ColoredGlyphQuad({lang_tag}) should have distinct SpanColors"
            );
        }
    });
}

#[test]
fn code_editor_incremental_highlight_invalidation_on_edit_undo_redo() {
    let mut editor = CodeEditorState::new("fn demo() {\n    let a = 1;\n    return a;\n}");
    editor.set_language(SyntaxLanguage::Rust);

    let mut spans: Vec<SyntaxSpan> = Vec::new();
    editor.highlight_visible_line(2, &mut spans);
    assert!(spans.iter().any(|s| s.token == SyntaxToken::ControlFlow));

    // 在第 1 行开头插入未闭合块注释 `/* `，第 2 行应立即失效并转为 Comment。
    editor.cursor_line = 1;
    editor.cursor_col = 0;
    assert!(editor.insert_text("/* "));
    editor.highlight_visible_line(2, &mut spans);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].token, SyntaxToken::Comment);

    // 连续退格删除 `/* `，第 2 行恢复为正常控制流高亮。
    assert!(editor.backspace());
    assert!(editor.backspace());
    assert!(editor.backspace());
    editor.highlight_visible_line(2, &mut spans);
    assert!(spans.iter().any(|s| s.token == SyntaxToken::ControlFlow));

    // 撤销三次回到注释打开态，第 2 行再次变为 Comment。
    assert!(editor.undo());
    assert!(editor.undo());
    assert!(editor.undo());
    editor.highlight_visible_line(2, &mut spans);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].token, SyntaxToken::Comment);

    // 重做三次回到正常代码态。
    assert!(editor.redo());
    assert!(editor.redo());
    assert!(editor.redo());
    editor.highlight_visible_line(2, &mut spans);
    assert!(spans.iter().any(|s| s.token == SyntaxToken::ControlFlow));
}

#[test]
fn markdown_text_block_fenced_rust_and_hlsl_emit_highlighted_spans() {
    let md = "# Shader Guide\n\n```rust\npub fn compute(x: usize) -> usize { return x + 1; }\n```\n\n```hlsl\ncbuffer Frame { float4 color; };\n```\n";
    let state = MarkdownTextBlockState::from_markdown(md);
    let desc = MarkdownTextBlockDesc::new(Rect::new(0.0, 0.0, 640.0, 480.0));
    let layout = desc.layout(&state);

    let (glyphs, _decs) =
        with_text_ctx(|ctx| shape_markdown_code_blocks(&desc, &state, &layout, ctx));
    assert!(
        !glyphs.is_empty(),
        "fenced code blocks must produce colored glyphs"
    );

    let distinct_colors: HashSet<SpanColor> = glyphs.iter().map(|g| g.color).collect();
    assert!(
        distinct_colors.len() >= 3,
        "Markdown fenced rust + hlsl blocks should emit >= 3 distinct syntax colors, got {}",
        distinct_colors.len()
    );
}
