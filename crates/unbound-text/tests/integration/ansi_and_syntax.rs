use std::time::Instant;

use unbound_text::ansi::{
    ANSI_FLAG_BOLD, ANSI_FLAG_DIM, ANSI_FLAG_INVERSE, ANSI_FLAG_ITALIC, ANSI_FLAG_STRIKETHROUGH,
    ANSI_FLAG_UNDERLINE, AnsiStyle, ansi_256_to_span_color, ansi_spans_to_text_spans,
    parse_ansi_line, parse_ansi_single_line, strip_ansi,
};
use unbound_text::syntax::{
    LineHighlightState, MODE_BLOCK_COMMENT, MODE_MARKUP_COMMENT, MODE_MULTILINE_STRING,
    MODE_NORMAL, MODE_RAW_STRING, SyntaxHighlightCache, SyntaxLanguage, SyntaxSpan, SyntaxToken,
    advance_line_state, highlight_line_stateful, spans_to_text_spans,
};
use unbound_text::{SpanColor, TextEngine, TextSpan, TextStyle};
use unbound_theme::Token;

#[test]
fn ansi_plain_text_fast_path_returns_zero_spans_and_exact_text() {
    let input = "plain ascii log line 0123456789 without escapes";
    let parsed = parse_ansi_single_line(input);
    assert_eq!(parsed.plain, input);
    assert!(parsed.spans.is_empty());
    assert_eq!(strip_ansi(input), input);

    let empty = parse_ansi_single_line("");
    assert!(empty.plain.is_empty());
    assert!(empty.spans.is_empty());
}

#[test]
fn ansi_all_16_standard_and_bright_fg_and_bg_colors() {
    for idx in 0u8..8 {
        let fg_std = format!("\x1b[{}mA\x1b[0m", 30 + idx);
        let parsed = parse_ansi_single_line(&fg_std);
        assert_eq!(parsed.plain, "A");
        assert_eq!(parsed.spans.len(), 1);
        assert_eq!(
            parsed.spans[0].style.fg,
            Some(SpanColor::Token(Token::ansi16(idx)))
        );
        assert_eq!(parsed.spans[0].style.bg, None);

        let fg_bright = format!("\x1b[{}mB\x1b[0m", 90 + idx);
        let parsed_bright = parse_ansi_single_line(&fg_bright);
        assert_eq!(parsed_bright.plain, "B");
        assert_eq!(parsed_bright.spans.len(), 1);
        assert_eq!(
            parsed_bright.spans[0].style.fg,
            Some(SpanColor::Token(Token::ansi16(idx + 8)))
        );

        let bg_std = format!("\x1b[{}mC\x1b[0m", 40 + idx);
        let parsed_bg = parse_ansi_single_line(&bg_std);
        assert_eq!(parsed_bg.plain, "C");
        assert_eq!(parsed_bg.spans.len(), 1);
        assert_eq!(parsed_bg.spans[0].style.fg, None);
        assert_eq!(
            parsed_bg.spans[0].style.bg,
            Some(SpanColor::Token(Token::ansi16(idx)))
        );

        let bg_bright = format!("\x1b[{}mD\x1b[0m", 100 + idx);
        let parsed_bg_bright = parse_ansi_single_line(&bg_bright);
        assert_eq!(parsed_bg_bright.plain, "D");
        assert_eq!(parsed_bg_bright.spans.len(), 1);
        assert_eq!(
            parsed_bg_bright.spans[0].style.bg,
            Some(SpanColor::Token(Token::ansi16(idx + 8)))
        );
    }
}

#[test]
fn ansi_256_color_cube_and_grayscale_decoding() {
    assert_eq!(
        ansi_256_to_span_color(0),
        SpanColor::Token(Token::ansi16(0))
    );
    assert_eq!(
        ansi_256_to_span_color(15),
        SpanColor::Token(Token::ansi16(15))
    );
    assert_eq!(ansi_256_to_span_color(16), SpanColor::Rgba([0, 0, 0, 255]));
    assert_eq!(
        ansi_256_to_span_color(231),
        SpanColor::Rgba([255, 255, 255, 255])
    );
    assert_eq!(ansi_256_to_span_color(232), SpanColor::Rgba([8, 8, 8, 255]));
    assert_eq!(
        ansi_256_to_span_color(255),
        SpanColor::Rgba([238, 238, 238, 255])
    );

    let line = parse_ansi_single_line("\x1b[38;5;196;48;5;240mX\x1b[0m");
    assert_eq!(line.plain, "X");
    assert_eq!(line.spans.len(), 1);
    assert_eq!(
        line.spans[0].style.fg,
        Some(SpanColor::Rgba([255, 0, 0, 255]))
    );
    assert_eq!(
        line.spans[0].style.bg,
        Some(SpanColor::Rgba([88, 88, 88, 255]))
    );
}

#[test]
fn ansi_truecolor_semicolon_and_iso_colon_variants() {
    let raw = "\x1b[38;2;12;34;56;48;2;78;90;123mS\x1b[0m\x1b[38:2::255:128:0;48:2::1:2:3mC\x1b[m";
    let line = parse_ansi_single_line(raw);
    assert_eq!(line.plain, "SC");
    assert_eq!(line.spans.len(), 2);

    assert_eq!(
        line.spans[0].style.fg,
        Some(SpanColor::Rgba([12, 34, 56, 255]))
    );
    assert_eq!(
        line.spans[0].style.bg,
        Some(SpanColor::Rgba([78, 90, 123, 255]))
    );

    assert_eq!(
        line.spans[1].style.fg,
        Some(SpanColor::Rgba([255, 128, 0, 255]))
    );
    assert_eq!(
        line.spans[1].style.bg,
        Some(SpanColor::Rgba([1, 2, 3, 255]))
    );
}

#[test]
fn ansi_attributes_individual_resets_and_empty_reset() {
    let raw = "\x1b[1;2;3;4;7;9mALL\x1b[22mNO_BD\x1b[23mNO_I\x1b[24mNO_U\x1b[27mNO_INV\x1b[29mNONE\x1b[1;31mRED\x1b[mPLAIN";
    let line = parse_ansi_single_line(raw);
    assert_eq!(line.plain, "ALLNO_BDNO_INO_UNO_INVNONEREDPLAIN");
    assert_eq!(line.spans.len(), 6);

    let s0 = line.spans[0].style;
    assert_eq!(
        s0.flags,
        ANSI_FLAG_BOLD
            | ANSI_FLAG_DIM
            | ANSI_FLAG_ITALIC
            | ANSI_FLAG_UNDERLINE
            | ANSI_FLAG_INVERSE
            | ANSI_FLAG_STRIKETHROUGH
    );
    assert!(s0.is_bold() && s0.is_dim() && s0.is_italic());
    assert!(s0.is_underline() && s0.is_inverse() && s0.is_strikethrough());

    let s1 = line.spans[1].style;
    assert!(!s1.is_bold() && !s1.is_dim() && s1.is_italic() && s1.is_underline());

    let s2 = line.spans[2].style;
    assert!(!s2.is_italic() && s2.is_underline() && s2.is_inverse());

    let s3 = line.spans[3].style;
    assert!(!s3.is_underline() && s3.is_inverse() && s3.is_strikethrough());

    let s4 = line.spans[4].style;
    assert!(!s4.is_inverse() && s4.is_strikethrough());

    assert_eq!(line.plain.get(line.spans[5].range.clone()), Some("RED"));
    assert_eq!(
        line.spans[5].style.fg,
        Some(SpanColor::Token(Token::ANSI_RED))
    );
    assert!(line.spans[5].style.is_bold());
}

#[test]
fn ansi_cross_line_state_persistence_carries_and_resets() {
    let mut state = AnsiStyle::default();
    let l1 = parse_ansi_line("\x1b[1;38;2;200;100;50mline one", &mut state);
    assert_eq!(l1.plain, "line one");
    assert!(!state.is_default());

    let l2 = parse_ansi_line("line two plain", &mut state);
    assert_eq!(l2.plain, "line two plain");
    assert_eq!(l2.spans.len(), 1);
    assert_eq!(l2.spans[0].range, 0..l2.plain.len());
    assert_eq!(
        l2.spans[0].style.fg,
        Some(SpanColor::Rgba([200, 100, 50, 255]))
    );
    assert!(l2.spans[0].style.is_bold());

    let l3 = parse_ansi_line("tail\x1b[0m reset", &mut state);
    assert_eq!(l3.plain, "tail reset");
    assert_eq!(l3.spans.len(), 1);
    assert_eq!(l3.plain.get(l3.spans[0].range.clone()), Some("tail"));
    assert!(state.is_default());
}

#[test]
fn ansi_malformed_osc_4kib_guard_cursor_strip_and_utf8_interleaving() {
    let malformed = "pre\x1b[38;2;255mid\x1bP12345unterminated";
    let parsed_malformed = parse_ansi_single_line(malformed);
    assert!(parsed_malformed.plain.starts_with("pre"));

    let trailing_esc = parse_ansi_single_line("abc\x1b");
    assert_eq!(trailing_esc.plain, "abc");

    let mut huge_osc = String::from("\x1b]0;");
    huge_osc.push_str(&"x".repeat(4200));
    huge_osc.push_str("AFTER");
    let guarded = parse_ansi_single_line(&huge_osc);
    assert!(guarded.plain.ends_with("AFTER"));
    assert!(guarded.plain.len() < 200);

    let cursor_raw = "\x1b[2K\x1b[1A\x1b[?25lclean\x1b[?25h";
    assert_eq!(strip_ansi(cursor_raw), "clean");
    let cursor_parsed = parse_ansi_single_line(cursor_raw);
    assert_eq!(cursor_parsed.plain, "clean");
    assert!(cursor_parsed.spans.is_empty());

    let utf8_raw = "\u{03B1}\u{03B2}\x1b[32m\u{1F680}\u{2713}\x1b[0m\u{03C9}";
    let utf8_parsed = parse_ansi_single_line(utf8_raw);
    assert_eq!(
        utf8_parsed.plain,
        "\u{03B1}\u{03B2}\u{1F680}\u{2713}\u{03C9}"
    );
    assert_eq!(utf8_parsed.spans.len(), 1);
    let r = utf8_parsed.spans[0].range.clone();
    assert!(utf8_parsed.plain.is_char_boundary(r.start));
    assert!(utf8_parsed.plain.is_char_boundary(r.end));
    assert_eq!(utf8_parsed.plain.get(r), Some("\u{1F680}\u{2713}"));
}

#[test]
fn ansi_spans_to_text_spans_handles_inverse_swap_and_gap_filling() {
    let raw = "lead \x1b[7;31mINV\x1b[0m mid \x1b[7;32;44mBOTH\x1b[0m tail";
    let parsed = parse_ansi_single_line(raw);
    let base = TextStyle::monospace(12.5);
    let default_fg = SpanColor::Token(Token::CODE_TEXT);
    let text_spans = ansi_spans_to_text_spans(parsed.plain.len(), &parsed.spans, &base, default_fg);

    assert_eq!(text_spans.len(), 5);
    let mut cursor = 0usize;
    for ts in &text_spans {
        assert_eq!(ts.range.start, cursor);
        assert!(ts.range.end > ts.range.start);
        cursor = ts.range.end;
    }
    assert_eq!(cursor, parsed.plain.len());

    assert_eq!(parsed.plain.get(text_spans[1].range.clone()), Some("INV"));
    assert_eq!(text_spans[1].color, SpanColor::Token(Token::CODE_BG));
    assert_eq!(
        text_spans[1].background,
        Some(SpanColor::Token(Token::ANSI_RED))
    );

    assert_eq!(parsed.plain.get(text_spans[3].range.clone()), Some("BOTH"));
    assert_eq!(text_spans[3].color, SpanColor::Token(Token::ANSI_BLUE));
    assert_eq!(
        text_spans[3].background,
        Some(SpanColor::Token(Token::ANSI_GREEN))
    );

    assert!(ansi_spans_to_text_spans(0, &[], &base, default_fg).is_empty());
}

#[test]
fn syntax_all_52_languages_resolve_tags_extensions_and_display_names() {
    assert_eq!(SyntaxLanguage::ALL.len(), 52);

    let expected_mappings: [(SyntaxLanguage, &str, &str); 52] = [
        (SyntaxLanguage::Rust, "rust", ".rs"),
        (SyntaxLanguage::C, "c", ".h"),
        (SyntaxLanguage::Cpp, "c++", ".hpp"),
        (SyntaxLanguage::CSharp, "csharp", ".cs"),
        (SyntaxLanguage::Go, "golang", ".go"),
        (SyntaxLanguage::Java, "java", ".java"),
        (SyntaxLanguage::Kotlin, "kotlin", ".kt"),
        (SyntaxLanguage::Swift, "swift", ".swift"),
        (SyntaxLanguage::Zig, "zig", ".zig"),
        (SyntaxLanguage::JavaScript, "javascript", ".jsx"),
        (SyntaxLanguage::TypeScript, "typescript", ".tsx"),
        (SyntaxLanguage::Dart, "dart", ".dart"),
        (SyntaxLanguage::Scala, "scala", ".sc"),
        (SyntaxLanguage::ObjC, "objective-c", ".mm"),
        (SyntaxLanguage::Php, "php", ".phtml"),
        (SyntaxLanguage::Hlsl, "hlsl", ".fxh"),
        (SyntaxLanguage::Glsl, "glsl", ".frag"),
        (SyntaxLanguage::Wgsl, "wgsl", ".wgsl"),
        (SyntaxLanguage::Msl, "metal", ".msl"),
        (SyntaxLanguage::Python, "python", ".py"),
        (SyntaxLanguage::Shell, "bash", ".sh"),
        (SyntaxLanguage::PowerShell, "powershell", ".ps1"),
        (SyntaxLanguage::Ruby, "ruby", ".rb"),
        (SyntaxLanguage::Perl, "perl", ".pl"),
        (SyntaxLanguage::Elixir, "elixir", ".exs"),
        (SyntaxLanguage::R, "rlang", ".r"),
        (SyntaxLanguage::Nix, "nix", ".nix"),
        (SyntaxLanguage::Dockerfile, "docker", "Dockerfile"),
        (SyntaxLanguage::Makefile, "makefile", ".mk"),
        (SyntaxLanguage::CMake, "cmake", "CMakeLists.txt"),
        (SyntaxLanguage::Toml, "toml", ".toml"),
        (SyntaxLanguage::Yaml, "yaml", ".yml"),
        (SyntaxLanguage::Sql, "sql", ".pgsql"),
        (SyntaxLanguage::Lua, "lua", ".luau"),
        (SyntaxLanguage::Haskell, "haskell", ".hs"),
        (SyntaxLanguage::Assembly, "assembly", ".asm"),
        (SyntaxLanguage::SpirvAsm, "spvasm", ".spirv"),
        (SyntaxLanguage::Batch, "batch", ".cmd"),
        (SyntaxLanguage::Html, "html", ".htm"),
        (SyntaxLanguage::Xml, "xml", ".svg"),
        (SyntaxLanguage::Css, "css", ".scss"),
        (SyntaxLanguage::LaTeX, "latex", ".tex"),
        (SyntaxLanguage::Markdown, "markdown", ".md"),
        (SyntaxLanguage::Json, "json", ".jsonc"),
        (SyntaxLanguage::Ini, "ini", ".cfg"),
        (SyntaxLanguage::Proto, "protobuf", ".proto"),
        (SyntaxLanguage::GraphQl, "graphql", ".gql"),
        (SyntaxLanguage::Diff, "diff", ".patch"),
        (SyntaxLanguage::Log, "log", ".logs"),
        (SyntaxLanguage::Csv, "csv", ".tsv"),
        (SyntaxLanguage::Hex, "hex", ".hexdump"),
        (SyntaxLanguage::PlainText, "plaintext", ".txt"),
    ];

    for (idx, &(lang, tag, ext)) in expected_mappings.iter().enumerate() {
        assert_eq!(SyntaxLanguage::ALL[idx], lang);
        assert!(!lang.display_name().is_empty());
        assert_eq!(SyntaxLanguage::from_tag(tag), lang);
        assert_eq!(SyntaxLanguage::from_extension(ext), lang);
    }
}

#[test]
fn syntax_multiline_stateful_constructs_across_languages() {
    let rust_lines = [
        "/* level 1 /* level 2",
        "still level 2 */ back to level 1",
        "closed */ let raw = r##\"hello \"# not end",
        "line inside raw string",
        "done\"##; let n = 42;",
    ];
    let mut st = LineHighlightState::default();
    let (s0, st1) = highlight_line_stateful(SyntaxLanguage::Rust, rust_lines[0], st);
    assert_eq!(st1.mode, MODE_BLOCK_COMMENT);
    assert_eq!(st1.depth_or_count, 2);
    assert!(s0.iter().all(|s| s.token == SyntaxToken::Comment));

    let (_s1, st2) = highlight_line_stateful(SyntaxLanguage::Rust, rust_lines[1], st1);
    assert_eq!(st2.mode, MODE_BLOCK_COMMENT);
    assert_eq!(st2.depth_or_count, 1);

    let (s2, st3) = highlight_line_stateful(SyntaxLanguage::Rust, rust_lines[2], st2);
    assert_eq!(st3.mode, MODE_RAW_STRING);
    assert_eq!(st3.depth_or_count, 2);
    assert!(s2.iter().any(|s| s.token == SyntaxToken::Keyword));

    let (s3, st4) = highlight_line_stateful(SyntaxLanguage::Rust, rust_lines[3], st3);
    assert_eq!(s3.len(), 1);
    assert_eq!(s3[0].token, SyntaxToken::String);
    assert_eq!(st4.mode, MODE_RAW_STRING);

    let (s4, st5) = highlight_line_stateful(SyntaxLanguage::Rust, rust_lines[4], st4);
    assert_eq!(st5.mode, MODE_NORMAL);
    assert!(s4.iter().any(|s| s.token == SyntaxToken::Number));

    for lang in [
        SyntaxLanguage::C,
        SyntaxLanguage::Hlsl,
        SyntaxLanguage::Glsl,
    ] {
        let (_, mid) =
            highlight_line_stateful(lang, "/* outer /* inner", LineHighlightState::default());
        assert_eq!(mid.mode, MODE_BLOCK_COMMENT);
        assert_eq!(mid.depth_or_count, 1);
        let (end_spans, done) = highlight_line_stateful(lang, "close */ float x = 1.0;", mid);
        assert_eq!(done.mode, MODE_NORMAL);
        assert!(end_spans.iter().any(|s| s.token == SyntaxToken::Type));
    }

    st = LineHighlightState::default();
    let (_, py1) = highlight_line_stateful(SyntaxLanguage::Python, "doc = \"\"\"first line", st);
    assert_eq!(py1.mode, MODE_MULTILINE_STRING);
    let (py_mid, py2) = highlight_line_stateful(SyntaxLanguage::Python, "second line", py1);
    assert_eq!(py_mid.len(), 1);
    assert_eq!(py_mid[0].token, SyntaxToken::String);
    let (_, py3) = highlight_line_stateful(SyntaxLanguage::Python, "end\"\"\"", py2);
    assert_eq!(py3.mode, MODE_NORMAL);

    let (_, html1) = highlight_line_stateful(
        SyntaxLanguage::Html,
        "<!-- start",
        LineHighlightState::default(),
    );
    assert_eq!(html1.mode, MODE_MARKUP_COMMENT);
    let (html_mid, html2) = highlight_line_stateful(SyntaxLanguage::Html, "body", html1);
    assert_eq!(html_mid[0].token, SyntaxToken::Comment);
    let (_, html3) = highlight_line_stateful(SyntaxLanguage::Html, "end --> <p>", html2);
    assert_eq!(html3.mode, MODE_NORMAL);

    let (_, lua1) = highlight_line_stateful(
        SyntaxLanguage::Lua,
        "--[[ block",
        LineHighlightState::default(),
    );
    assert_eq!(lua1.mode, MODE_BLOCK_COMMENT);
    let (_, lua2) = highlight_line_stateful(SyntaxLanguage::Lua, "end ]] local a = 1", lua1);
    assert_eq!(lua2.mode, MODE_NORMAL);

    let (_, ps1) = highlight_line_stateful(
        SyntaxLanguage::PowerShell,
        "<# comment",
        LineHighlightState::default(),
    );
    assert_eq!(ps1.mode, MODE_BLOCK_COMMENT);
    let (_, ps2) = highlight_line_stateful(SyntaxLanguage::PowerShell, "done #> $x = 1", ps1);
    assert_eq!(ps2.mode, MODE_NORMAL);
}

#[test]
fn syntax_json_diff_and_four_shader_builtins() {
    let json_line = "  \"name\": \"unbound\", \"count\": 42, \"ok\": true";
    let (json_spans, _) = highlight_line_stateful(
        SyntaxLanguage::Json,
        json_line,
        LineHighlightState::default(),
    );
    let key_span = json_spans
        .iter()
        .find(|s| json_line.get(s.range.clone()) == Some("\"name\""))
        .expect("JSON key span missing");
    let val_span = json_spans
        .iter()
        .find(|s| json_line.get(s.range.clone()) == Some("\"unbound\""))
        .expect("JSON string value span missing");
    assert_eq!(key_span.token, SyntaxToken::Attribute);
    assert_eq!(val_span.token, SyntaxToken::String);
    assert!(json_spans.iter().any(|s| s.token == SyntaxToken::Number));
    assert!(json_spans.iter().any(|s| s.token == SyntaxToken::Constant));

    let (d_add, _) = highlight_line_stateful(
        SyntaxLanguage::Diff,
        "+added line",
        LineHighlightState::default(),
    );
    let (d_del, _) = highlight_line_stateful(
        SyntaxLanguage::Diff,
        "-removed line",
        LineHighlightState::default(),
    );
    let (d_hunk, _) = highlight_line_stateful(
        SyntaxLanguage::Diff,
        "@@ -10,4 +10,6 @@",
        LineHighlightState::default(),
    );
    assert_eq!(d_add[0].token, SyntaxToken::DiffAdd);
    assert_eq!(d_del[0].token, SyntaxToken::DiffDel);
    assert_eq!(d_hunk[0].token, SyntaxToken::DiffHunk);

    let shader_cases = [
        (
            SyntaxLanguage::Hlsl,
            "cbuffer Frame { float4x4 mvp; Texture2D tex; };",
        ),
        (
            SyntaxLanguage::Glsl,
            "layout(binding = 0) uniform sampler2D u_tex; vec4 c;",
        ),
        (
            SyntaxLanguage::Wgsl,
            "@fragment fn fs_main() -> vec4f { var t: texture_2d<f32>; }",
        ),
        (
            SyntaxLanguage::Msl,
            "fragment float4 frag(texture2d<half> tex) { return float4(1.0); }",
        ),
    ];
    for (lang, line) in shader_cases {
        let (spans, _) = highlight_line_stateful(lang, line, LineHighlightState::default());
        assert!(
            spans.iter().any(|s| s.token == SyntaxToken::Keyword),
            "{lang:?} should emit Keyword token"
        );
        assert!(
            spans.iter().any(|s| s.token == SyntaxToken::Type),
            "{lang:?} should emit Type token"
        );
        let text_spans = spans_to_text_spans(&spans, &TextStyle::monospace(12.0));
        assert!(!text_spans.is_empty());
    }
}

#[test]
fn syntax_highlight_cache_10k_lines_incremental_convergence_and_perf_bound() {
    let mut lines: Vec<String> = (0..10_500)
        .map(|i| format!("pub fn shader_step_{i}(v: usize) -> usize {{ return v + {i}; }}"))
        .collect();

    let mut cache = SyntaxHighlightCache::new(SyntaxLanguage::Rust);
    let mut spans: Vec<SyntaxSpan> = Vec::new();

    let start = Instant::now();
    for idx in 10_460..10_500 {
        cache.highlight_visible_line(&lines, idx, &mut spans);
        assert!(spans.iter().any(|s| s.token == SyntaxToken::Keyword));
        assert!(spans.iter().any(|s| s.token == SyntaxToken::ControlFlow));
    }
    let elapsed_ms = start.elapsed().as_millis();
    assert!(
        elapsed_ms < 2_000,
        "10,500-line state advance + visible window highlight took {elapsed_ms}ms"
    );

    lines[100] = "/* open unclosed block comment".to_owned();
    cache.invalidate_from_line(100);
    cache.highlight_visible_line(&lines, 10_499, &mut spans);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].token, SyntaxToken::Comment);
    assert_eq!(cache.line_state(10_499).mode, MODE_BLOCK_COMMENT);

    lines[101] = "close block comment */".to_owned();
    cache.invalidate_from_line(101);
    cache.highlight_visible_line(&lines, 102, &mut spans);
    assert_eq!(cache.line_state(102).mode, MODE_NORMAL);
    assert!(spans.iter().any(|s| s.token == SyntaxToken::Keyword));

    cache.highlight_visible_line(&lines, 10_499, &mut spans);
    assert_eq!(cache.line_state(10_499).mode, MODE_NORMAL);
    assert!(spans.iter().any(|s| s.token == SyntaxToken::ControlFlow));

    let hlsl_sample = ["/* hlsl block", "end */ float4 pos = float4(0.0);"];
    let mut st_a = LineHighlightState::default();
    let mut st_b = LineHighlightState::default();
    for line in hlsl_sample {
        st_a = advance_line_state(SyntaxLanguage::Hlsl, st_a, line);
        let (_, next_b) = highlight_line_stateful(SyntaxLanguage::Hlsl, line, st_b);
        st_b = next_b;
        assert_eq!(st_a, st_b);
    }
}

#[test]
fn span_color_conversions_transparency_and_shape_rich_cache_invariance() {
    let tok_color = SpanColor::from(Token::PRIMARY);
    assert_eq!(tok_color, SpanColor::Token(Token::PRIMARY));
    assert!(!tok_color.is_transparent());

    let rgba_color = SpanColor::from([255u8, 0, 128, 255]);
    assert_eq!(rgba_color, SpanColor::Rgba([255, 0, 128, 255]));
    assert!(!rgba_color.is_transparent());

    assert!(SpanColor::Token(Token::NONE).is_transparent());
    assert!(SpanColor::Rgba([10, 20, 30, 0]).is_transparent());

    let mut engine = TextEngine::new();
    let base = TextStyle::monospace(13.0);
    let text = "fn render_frame(dt: f32) -> bool";

    let spans_a = vec![
        TextSpan::new(0..2, base.clone(), SpanColor::from(Token::PRIMARY)),
        TextSpan::new(3..15, base.clone(), SpanColor::from([255, 0, 128, 255]))
            .with_underline(true),
    ];
    let spans_b = vec![
        TextSpan::new(0..2, base.clone(), SpanColor::from(Token::ERROR)).with_dim(true),
        TextSpan::new(3..15, base.clone(), SpanColor::from([16, 200, 90, 255]))
            .with_background(SpanColor::from([30, 30, 40, 255]))
            .with_strikethrough(true),
    ];

    let _first = engine.shape_rich(text, &base, &spans_a, None);
    let stats_after_first = engine.stats();
    let _second = engine.shape_rich(text, &base, &spans_b, None);
    let stats_after_second = engine.stats();

    assert_eq!(
        stats_after_second.shape_misses,
        stats_after_first.shape_misses
    );
    assert_eq!(
        stats_after_second.shape_hits,
        stats_after_first.shape_hits + 1
    );
}

#[test]
fn batch_comment_handles_multibyte_cjk_and_emoji_without_panic() {
    let cases = [
        ("REM comment line", true),
        ("   ReM 中文注释内容", true), // lang-ok: UTF-8 CJK regression fixture
        ("rem", true),
        ("  :: 中文批处理注释", true), // lang-ok: UTF-8 CJK regression fixture
        ("中文命令行", false),         // lang-ok: UTF-8 CJK regression fixture
        ("re中文", false),             // lang-ok: UTF-8 CJK regression fixture
        ("🚀rem launch", false),
        ("🎉中文🚀", false), // lang-ok: UTF-8 Emoji+CJK regression fixture
    ];
    for (line, expect_comment) in cases {
        let (spans, _) =
            highlight_line_stateful(SyntaxLanguage::Batch, line, LineHighlightState::default());
        let has_comment = spans.iter().any(|sp| sp.token == SyntaxToken::Comment);
        assert_eq!(
            has_comment, expect_comment,
            "unexpected Batch comment classification for {line:?}"
        );
    }
}
