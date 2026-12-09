//! `CodeEditor` 多语言着色器高亮、只读切源刷新与虚拟化 `HexViewDesc` 集成测试。

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use unbound_gpu::data::PrimType;
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::Token;
use unbound_widgets::ControlState;
use unbound_widgets::code_block::{
    CodeLanguage, SyntaxToken, highlight_line_with_language, prescan_block_comments,
};
use unbound_widgets::code_editor::{CodeEditorDesc, CodeHighlighter, LanguageHighlighter};
use unbound_widgets::ergonomics::{TextCtx, UiWidget};
use unbound_widgets::hex_view::{
    HexDataSource, HexFieldSpan, HexViewDesc, emit_hex_view, visible_hex_row_range,
};

fn make_text_ctx<'a>(engine: &'a mut TextEngine, cache: &'a mut GlyphCache) -> TextCtx<'a> {
    TextCtx {
        engine,
        cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    }
}

fn collect_glyph_tokens(output: &unbound_widgets::WidgetOutput) -> BTreeSet<u32> {
    output
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph)
        .map(|p| p.fill_token_or_uv)
        .collect()
}

#[test]
fn hlsl_glsl_spirv_msl_json_produce_multicolor_token_buckets() {
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 1. HLSL
    let hlsl_lines = vec![
        "#pragma target 5.0".to_owned(),
        "cbuffer SceneCB : register(b0) { float4x4 viewProj; }".to_owned(),
        "Texture2D albedoTex : register(t0);".to_owned(),
        "float4 PSMain(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.5, 0.0, 1.0); }"
            .to_owned(),
    ];
    let hlsl_desc = CodeEditorDesc::new(rect, hlsl_lines.len(), 0)
        .with_lines(hlsl_lines)
        .with_language(CodeLanguage::Hlsl)
        .with_read_only(true);
    let hlsl_state = hlsl_desc.initial_state();
    let hlsl_out = hlsl_desc.emit_laid_out(
        101,
        rect,
        ControlState::default(),
        &hlsl_state,
        &mut text_ctx,
    );
    let hlsl_tokens = collect_glyph_tokens(&hlsl_out);
    assert!(
        hlsl_tokens.len() > 2,
        "HLSL should emit multiple foreground token buckets, got {hlsl_tokens:?}"
    );

    // 2. GLSL
    let glsl_lines = vec![
        "#version 450".to_owned(),
        "layout(location = 0) in vec3 aPos;".to_owned(),
        "uniform mat4 uMVP;".to_owned(),
        "void main() { gl_Position = uMVP * vec4(aPos, 1.0); }".to_owned(),
    ];
    let glsl_desc = CodeEditorDesc::new(rect, glsl_lines.len(), 0)
        .with_lines(glsl_lines)
        .with_language(CodeLanguage::Glsl)
        .with_read_only(true);
    let glsl_state = glsl_desc.initial_state();
    let glsl_out = glsl_desc.emit_laid_out(
        102,
        rect,
        ControlState::default(),
        &glsl_state,
        &mut text_ctx,
    );
    let glsl_tokens = collect_glyph_tokens(&glsl_out);
    assert!(
        glsl_tokens.len() > 2,
        "GLSL should emit multiple foreground token buckets, got {glsl_tokens:?}"
    );

    // 3. SPIR-V Assembly
    let spirv_lines = vec![
        "; SPIR-V disassembly".to_owned(),
        "OpCapability Shader".to_owned(),
        "%float = OpTypeFloat 32".to_owned(),
        "%ptr = OpTypePointer Input %float".to_owned(),
    ];
    let spirv_desc = CodeEditorDesc::new(rect, spirv_lines.len(), 0)
        .with_lines(spirv_lines)
        .with_language(CodeLanguage::SpirvAsm)
        .with_read_only(true);
    let spirv_state = spirv_desc.initial_state();
    let spirv_out = spirv_desc.emit_laid_out(
        103,
        rect,
        ControlState::default(),
        &spirv_state,
        &mut text_ctx,
    );
    let spirv_tokens = collect_glyph_tokens(&spirv_out);
    assert!(
        spirv_tokens.len() > 2,
        "SPIR-V should emit multiple foreground token buckets, got {spirv_tokens:?}"
    );

    // 4. MSL & JSON lexical dispatch
    let msl_spans = highlight_line_with_language(
        "kernel void cs_main(device float4* out [[buffer(0)]]) {}",
        CodeLanguage::Msl,
    );
    assert!(msl_spans.iter().any(|s| s.token == SyntaxToken::Keyword));
    assert!(msl_spans.iter().any(|s| s.token == SyntaxToken::Type));

    let json_spans = highlight_line_with_language(
        "{\"stage\": \"fragment\", \"bindings\": 4, \"enabled\": true}",
        CodeLanguage::Json,
    );
    assert!(json_spans.iter().any(|s| s.token == SyntaxToken::Keyword));
    assert!(json_spans.iter().any(|s| s.token == SyntaxToken::String));
    assert!(json_spans.iter().any(|s| s.token == SyntaxToken::Number));
    assert!(json_spans.iter().any(|s| s.token == SyntaxToken::Type));
}

#[test]
fn multiline_block_comments_highlight_correctly_across_lines() {
    let lines = vec![
        "float a = 1.0; /* start block".to_owned(),
        "   still inside comment: float4 cbuffer".to_owned(),
        "   end block */ float4 color = float4(1.0);".to_owned(),
    ];
    let states = prescan_block_comments(&lines);
    assert_eq!(states, vec![false, true, true]);

    let hl = LanguageHighlighter::from_lines(CodeLanguage::Hlsl, &lines);

    // 第 1 行：全部位于注释中。
    let line1_spans = hl.highlight_line(1, &lines[1]);
    assert_eq!(line1_spans.len(), 1);
    assert_eq!(line1_spans[0].token, Token::TEXT_SECONDARY);
    assert_eq!(line1_spans[0].start_col, 0);
    assert_eq!(line1_spans[0].end_col, lines[1].chars().count());

    // 第 2 行：前半段 `   end block */` 为注释，后半段 `float4` 恢复为类型高亮。
    let line2_spans = hl.highlight_line(2, &lines[2]);
    assert_eq!(line2_spans[0].token, Token::TEXT_SECONDARY);
    assert!(
        line2_spans.iter().any(|s| {
            s.token == SyntaxToken::Type.token() || s.token == SyntaxToken::Keyword.token()
        }),
        "code after closing */ must be highlighted as Type/Keyword: {line2_spans:?}"
    );
}

#[test]
fn read_only_sync_state_refreshes_source_and_resets_scroll_and_selection() {
    let rect = Rect::new(0.0, 0.0, 500.0, 200.0);
    let shader_a = vec![
        "// Shader A".to_owned(),
        "float4 mainA() : SV_Target { return 1.0; }".to_owned(),
        "float extra = 2.0;".to_owned(),
    ];
    let desc_a = CodeEditorDesc::new(rect, shader_a.len(), 0)
        .with_lines(shader_a)
        .with_language(CodeLanguage::Hlsl)
        .with_read_only(true);
    let mut state = desc_a.initial_state();
    state.scroll_y = 40.0;
    state.scroll_x = 16.0;
    state.cursor_line = 2;
    state.cursor_col = 5;
    state.selection = Some(((1, 0), (1, 6)));

    // 传入相同的源码：只读同步不得重置当前滚动位置和选区。
    desc_a.sync_state(&mut state);
    assert_eq!(state.scroll_y, 40.0);
    assert!(state.selection.is_some());

    // 切换到新着色器源码：只读 sync_state 必须立即更新 source 并重置滚动与选区。
    let shader_b = vec![
        "; Shader B (SPIR-V)".to_owned(),
        "OpCapability Shader".to_owned(),
    ];
    let desc_b = CodeEditorDesc::new(rect, shader_b.len(), 0)
        .with_lines(shader_b)
        .with_language(CodeLanguage::SpirvAsm)
        .with_read_only(true);
    desc_b.sync_state(&mut state);

    assert_eq!(state.source, "; Shader B (SPIR-V)\nOpCapability Shader");
    assert_eq!(state.scroll_y, 0.0);
    assert_eq!(state.scroll_x, 0.0);
    assert_eq!(state.cursor_line, 0);
    assert_eq!(state.cursor_col, 0);
    assert!(state.selection.is_none());
}

#[test]
fn code_editor_highlight_lines_emit_diagnostic_strips() {
    let rect = Rect::new(0.0, 0.0, 480.0, 200.0);
    let lines = vec![
        "OpCapability Shader".to_owned(),
        "%1 = OpLoad %float %ptr".to_owned(),
        "OpReturn".to_owned(),
    ];
    let desc_plain = CodeEditorDesc::new(rect, lines.len(), 0).with_lines(lines.clone());
    let out_plain = unbound_widgets::code_editor::emit_code_editor(
        1,
        &desc_plain,
        ControlState::default(),
        &[],
    );
    assert_eq!(out_plain.primitives.len(), 7);

    let desc_diag = desc_plain.with_highlight_lines(vec![1]);
    let out_diag =
        unbound_widgets::code_editor::emit_code_editor(1, &desc_diag, ControlState::default(), &[]);
    assert_eq!(out_diag.primitives.len(), 8);
    assert_eq!(
        out_diag.primitives[7].fill_token_or_uv,
        u32::from(Token::WARNING_SOFT.raw())
    );
}

#[test]
fn hex_view_virtual_row_clipping_and_field_span_highlights() {
    // 1 MiB 虚拟分页数据源：验证仅读取可见窗口字节，绝不扫描全量缓冲。
    let total_bytes = 1_048_576usize;
    let total_rows = total_bytes / 16;
    let max_bytes_read = Arc::new(AtomicUsize::new(0));
    let max_bytes_ref = Arc::clone(&max_bytes_read);

    let data = HexDataSource::from_paged(total_bytes, move |offset, len| {
        max_bytes_ref.fetch_max(len, Ordering::Relaxed);
        (offset..offset + len).map(|i| (i & 0xFF) as u8).collect()
    });

    let rect = Rect::new(0.0, 0.0, 680.0, 120.0);
    // 滚动到第 1000 行附近（偏移 0x3E80）
    let scroll_y = 1000.0 * 20.0;
    let (first_row, end_row) = visible_hex_row_range(rect.height(), scroll_y, 20.0, total_rows);
    assert_eq!(first_row, 1000);
    assert!(end_row <= 1008);

    let field_offset = 1001 * 16 + 2;
    let spans = vec![
        HexFieldSpan::new(field_offset, 4, "Header.Magic", Token::PRIMARY),
        HexFieldSpan::new(field_offset + 6, 4, "Header.Size", Token::WARNING),
        // 不可见区域的字段应被裁剪，不产生额外图元。
        HexFieldSpan::new(16, 4, "Offscreen.Field", Token::ERROR),
    ];

    let desc = HexViewDesc::new(rect, data)
        .with_scroll(Vec2::new(0.0, scroll_y))
        .with_field_spans(spans)
        .with_selected_byte(Some(field_offset));

    assert_eq!(desc.visible_row_range(), (first_row, end_row));
    assert_eq!(
        desc.field_at(field_offset).map(|s| s.label.as_str()),
        Some("Header.Magic")
    );

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);
    let mut state = desc.initial_state();
    let out = desc.emit_laid_out(202, rect, ControlState::default(), &state, &mut text_ctx);

    // 单次分页读取量远小于 1 MiB（仅数行 * 16 字节）。
    let read_max = max_bytes_read.load(Ordering::Relaxed);
    assert!(
        read_max > 0 && read_max <= 256,
        "unexpected read_max={read_max}"
    );

    // 确认结构体字段高亮图元使用各自 Color Token 且离屏字段未发射。
    let rect_tokens: BTreeSet<u32> = out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::RoundedRect)
        .map(|p| p.fill_token_or_uv)
        .collect();
    assert!(rect_tokens.contains(&u32::from(Token::PRIMARY.raw())));
    assert!(rect_tokens.contains(&u32::from(Token::WARNING.raw())));
    assert!(rect_tokens.contains(&u32::from(Token::SELECTION.raw())));
    assert!(!rect_tokens.contains(&u32::from(Token::ERROR.raw())));

    // 验证选中字节与行偏移定位。
    state.select_byte(32_005, total_bytes);
    assert_eq!(state.selected_row(), Some(2000));
    state.scroll_to_offset(32_005, rect.height(), total_bytes);
    assert!(state.scroll_y > scroll_y);

    // 验证空字形直接调用 emit_hex_view 也能正常发射背景与字段条带。
    let raw_out = emit_hex_view(203, &desc, ControlState::default(), &[]);
    assert!(raw_out.hit.is_some());
}
