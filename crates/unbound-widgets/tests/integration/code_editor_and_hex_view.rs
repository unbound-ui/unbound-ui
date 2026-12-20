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
use unbound_widgets::code_editor::{
    CodeEditorDesc, CodeHighlightProvider, CodeHighlightSpan, CodeHighlighter, LanguageHighlighter,
};
use unbound_widgets::ergonomics::{TextCtx, UiWidget};
use unbound_widgets::hex_view::{
    HexDataSource, HexFieldSpan, HexViewDesc, emit_hex_view, visible_hex_row_range,
};
use unbound_widgets::soft_wrap::{SoftWrapMode, SoftWrapStrategy};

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
    assert_eq!(out_plain.primitives.len(), 6);

    let desc_diag = desc_plain.with_highlight_lines(vec![1]);
    let out_diag =
        unbound_widgets::code_editor::emit_code_editor(1, &desc_diag, ControlState::default(), &[]);
    assert_eq!(out_diag.primitives.len(), 7);
    assert_eq!(
        out_diag.primitives[6].fill_token_or_uv,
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

#[test]
fn code_editor_single_pass_monospace_tab_expansion_and_horizontal_clip() {
    let rect = Rect::new(0.0, 0.0, 520.0, 160.0);
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 1. 同一行经词法高亮与 Tab 展开后，应保持等宽连续步进，且 Tab 展开精确右移 4 个等宽列。
    let plain_lines = vec!["let value = 42;".to_owned()];
    let tabbed_lines = vec!["\tlet value = 42;".to_owned()];

    let plain_desc = CodeEditorDesc::new(rect, 1, 0)
        .with_lines(plain_lines)
        .with_read_only(true);
    let tabbed_desc = CodeEditorDesc::new(rect, 1, 0)
        .with_lines(tabbed_lines)
        .with_read_only(true);

    let plain_state = plain_desc.initial_state();
    let tabbed_state = tabbed_desc.initial_state();

    let plain_out = plain_desc.emit_laid_out(
        301,
        rect,
        ControlState::default(),
        &plain_state,
        &mut text_ctx,
    );
    let tabbed_out = tabbed_desc.emit_laid_out(
        302,
        rect,
        ControlState::default(),
        &tabbed_state,
        &mut text_ctx,
    );

    // 提取代码区（行号槽右侧）字形的 X 坐标。
    let gutter_right = plain_out.primitives[1].local_pos[0] + plain_out.primitives[1].size[0];
    let mut plain_xs: Vec<f32> = plain_out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph && p.local_pos[0] > gutter_right)
        .map(|p| p.local_pos[0])
        .collect();
    let mut tabbed_xs: Vec<f32> = tabbed_out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph && p.local_pos[0] > gutter_right)
        .map(|p| p.local_pos[0])
        .collect();
    plain_xs.sort_by(f32::total_cmp);
    tabbed_xs.sort_by(f32::total_cmp);

    assert!(plain_xs.len() >= 10, "expected rendered code glyphs");
    assert_eq!(plain_xs.len(), tabbed_xs.len());

    // 验证词法高亮后的相邻字形之间不存在比例拼列造成的大片横向空缺。
    let mono_step = text_ctx
        .engine
        .shape(
            "0",
            &unbound_text::TextStyle::monospace(plain_desc.font_size),
        )
        .width;
    for pair in plain_xs.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(
            gap <= mono_step * 2.5 + 1.0,
            "unexpected horizontal gap {gap} between adjacent glyphs (mono_step={mono_step})"
        );
    }

    // Tab 展开 4 列后，首字形应右移约 4 * mono_step。
    let tab_shift = tabbed_xs[0] - plain_xs[0];
    assert!(
        (tab_shift - mono_step * 4.0).abs() <= 1.5,
        "tab shift {tab_shift} should equal 4 * mono_step ({})",
        mono_step * 4.0
    );

    // 外部高亮提供器在含 Tab 行上同样应正确重映射高亮区间并产出多色桶。
    let ext_desc = CodeEditorDesc::new(rect, 1, 0)
        .with_lines(vec!["\tlet value = 42;".to_owned()])
        .with_highlighter(unbound_widgets::code_editor::CodeHighlightProvider::new(
            LanguageHighlighter::new(CodeLanguage::Rust),
        ))
        .with_read_only(true);
    let ext_state = ext_desc.initial_state();
    let ext_out = ext_desc.emit_laid_out(
        303,
        rect,
        ControlState::default(),
        &ext_state,
        &mut text_ctx,
    );
    assert!(
        collect_glyph_tokens(&ext_out).len() >= 3,
        "external highlighter with tabs should emit multiple token buckets"
    );

    // 2. 水平滚动传入 origin_x = text_origin_x - scroll_x 并按 [clip_left, clip_right] 裁切字形。
    let long_line = "let very_long_identifier_0123456789 = abcdefghijklmnopqrstuvwxyz_0123456789;";
    let scroll_x = mono_step * 10.0;
    let scrolled_desc = CodeEditorDesc::new(rect, 1, 0)
        .with_lines(vec![long_line.to_owned()])
        .with_scroll(Vec2::new(scroll_x, 0.0))
        .with_read_only(true);
    let scrolled_state = scrolled_desc.initial_state();
    let scrolled_out = scrolled_desc.emit_laid_out(
        304,
        rect,
        ControlState::default(),
        &scrolled_state,
        &mut text_ctx,
    );
    let clip_left = rect.origin.x + scrolled_out.primitives[1].size[0] + 4.0;
    let clip_right = rect.max().x - 4.0;
    let code_glyphs: Vec<_> = scrolled_out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph && p.local_pos[0] + p.size[0] > gutter_right)
        .collect();
    assert!(!code_glyphs.is_empty());
    for g in code_glyphs {
        assert!(
            g.local_pos[0] + g.size[0] > clip_left && g.local_pos[0] < clip_right,
            "scrolled glyph [{}, {}] leaked outside clip [{clip_left}, {clip_right}]",
            g.local_pos[0],
            g.local_pos[0] + g.size[0]
        );
    }
}

#[test]
fn code_editor_overlays_align_with_shaped_tab_and_cjk_glyphs() {
    let rect = Rect::new(0.0, 0.0, 640.0, 180.0);
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 混合 Tab、ASCII 与 CJK（\u{4E2D}\u{6587}）以及括号与搜索命中。
    let line = "\tlet \u{4E2D}\u{6587} = (abc);";
    let char_count = line.chars().count();
    let cjk_end_col = 7; // "\tlet " (5) + "\u{4E2D}\u{6587}" (2)
    let lparen_col = 10; // '(' 所在字符列
    let rparen_col = 14; // ')' 所在字符列

    // 先以相同等宽样式实测展开后的前缀宽度作为真值参照。
    let expanded_prefix = "    let \u{4E2D}\u{6587}";
    let expanded_to_lparen = "    let \u{4E2D}\u{6587} = ";
    let expanded_to_rparen = "    let \u{4E2D}\u{6587} = (abc";
    let mono_style = unbound_text::TextStyle::monospace(
        unbound_widgets::code_editor::CODE_EDITOR_DEFAULT_FONT_SIZE,
    );
    let expected_cjk_end_w = text_ctx.engine.shape(expanded_prefix, &mono_style).width;
    let expected_lparen_w = text_ctx.engine.shape(expanded_to_lparen, &mono_style).width;
    let expected_rparen_w = text_ctx.engine.shape(expanded_to_rparen, &mono_style).width;

    // 1. 光标位于 CJK 之后，验证插入符 X 与实测宽度一致。
    let desc_caret = CodeEditorDesc::new(rect, 1, 0)
        .with_lines(vec![line.to_owned()])
        .with_cursor_col(cjk_end_col);
    let state_caret = desc_caret.initial_state();
    // 验证 CodeEditorState 保持 PartialEq 纯净性。
    assert_eq!(state_caret, state_caret.clone());

    let out_caret = desc_caret.emit_laid_out(
        310,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state_caret,
        &mut text_ctx,
    );
    let gutter_w = out_caret.primitives[1].size[0];
    let text_origin_x = rect.origin.x + gutter_w + 10.0;
    let caret_x = out_caret.primitives[5].local_pos[0];
    assert!(
        (caret_x - (text_origin_x + expected_cjk_end_w)).abs() <= 1.5,
        "caret_x={caret_x} should align with shaped CJK+Tab end {}",
        text_origin_x + expected_cjk_end_w
    );

    // 2. 选区、括号匹配、搜索高亮与 IME 预编辑下划线全部与实测字形位置对齐。
    let desc_overlays = CodeEditorDesc::new(rect, 1, 0)
        .with_lines(vec![line.to_owned()])
        .with_cursor_col(lparen_col)
        .with_selection(Some((cjk_end_col, rparen_col)))
        .with_search_matches(vec![(0, lparen_col, rparen_col)], Some(0));
    let mut state_overlays = desc_overlays.initial_state();
    state_overlays.cursor_col = lparen_col;
    let out_overlays = desc_overlays.emit_laid_out(
        311,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state_overlays,
        &mut text_ctx,
    );
    // 槽位 3：选区条带起止 X 对齐实测宽度。
    let sel_x0 = out_overlays.primitives[3].local_pos[0];
    let sel_x1 = sel_x0 + out_overlays.primitives[3].size[0];
    assert!(
        (sel_x0 - (text_origin_x + expected_cjk_end_w)).abs() <= 1.5,
        "selection start {sel_x0} misaligned with {}",
        text_origin_x + expected_cjk_end_w
    );
    assert!(
        (sel_x1 - (text_origin_x + expected_rparen_w)).abs() <= 1.5,
        "selection end {sel_x1} misaligned with {}",
        text_origin_x + expected_rparen_w
    );
    // 槽位 4：括号匹配高亮（光标在 '('，匹配 ')'）对齐实测 ')' 位置。
    let brk_x = out_overlays.primitives[4].local_pos[0];
    assert!(
        (brk_x - (text_origin_x + expected_rparen_w)).abs() <= 1.5,
        "matching bracket x {brk_x} misaligned with {}",
        text_origin_x + expected_rparen_w
    );
    // 查找命中高亮条带对齐 '(' .. ')'。
    let search_prim = out_overlays
        .primitives
        .iter()
        .skip(6)
        .find(|p| p.fill_token_or_uv == u32::from(Token::WARNING.raw()))
        .expect("active search match primitive missing");
    assert!(
        (search_prim.local_pos[0] - (text_origin_x + expected_lparen_w)).abs() <= 1.5,
        "search match start {} misaligned with {}",
        search_prim.local_pos[0],
        text_origin_x + expected_lparen_w
    );

    // 3. IME 预编辑下划线与预编辑内光标对齐实测宽度。
    let preedit = "nihao";
    let desc_ime = CodeEditorDesc::new(rect, 1, 0)
        .with_lines(vec![line.to_owned()])
        .with_cursor_col(cjk_end_col)
        .with_ime_preedit(Some(preedit.to_owned()), Some((2, 2)));
    let state_ime = desc_ime.initial_state();
    let out_ime = desc_ime.emit_laid_out(
        312,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state_ime,
        &mut text_ctx,
    );
    let ime_underline = out_ime
        .primitives
        .iter()
        .skip(6)
        .find(|p| p.fill_token_or_uv == u32::from(Token::PREEDIT_UNDERLINE.raw()))
        .expect("IME preedit underline primitive missing");
    let expected_ime_end_w = text_ctx
        .engine
        .shape(&format!("{expanded_prefix}{preedit}"), &mono_style)
        .width;
    assert!(
        (ime_underline.local_pos[0] - (text_origin_x + expected_cjk_end_w)).abs() <= 1.5,
        "IME underline start {} misaligned",
        ime_underline.local_pos[0]
    );
    let ime_u_end = ime_underline.local_pos[0] + ime_underline.size[0];
    assert!(
        (ime_u_end - (text_origin_x + expected_ime_end_w)).abs() <= 1.5,
        "IME underline end {ime_u_end} misaligned with {}",
        text_origin_x + expected_ime_end_w
    );
    assert!(char_count > rparen_col);
}

#[test]
fn code_editor_gutter_api_and_read_only_sync_state_cursor_preservation() {
    let rect = Rect::new(0.0, 0.0, 540.0, 180.0);
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 1. start_line 与 min_gutter_digits 动态扩宽行号槽。
    let default_desc = CodeEditorDesc::new(rect, 3, 0).with_lines(vec![
        "a".to_owned(),
        "b".to_owned(),
        "c".to_owned(),
    ]);
    assert_eq!(default_desc.start_line, 1);
    assert_eq!(default_desc.min_gutter_digits, 3);
    assert_eq!(default_desc.gutter_digits(3), 3);

    let high_start = default_desc.clone().with_start_line(1000);
    assert_eq!(high_start.gutter_digits(3), 4);
    assert_eq!(high_start.display_line_number(0), Some(1000));
    assert_eq!(high_start.display_line_number(2), Some(1002));

    let wide_min = default_desc.clone().with_min_gutter_digits(5);
    assert_eq!(wide_min.gutter_digits(3), 5);

    let out_default = default_desc.emit_laid_out(
        320,
        rect,
        ControlState::default(),
        &default_desc.initial_state(),
        &mut text_ctx,
    );
    let out_high = high_start.emit_laid_out(
        321,
        rect,
        ControlState::default(),
        &high_start.initial_state(),
        &mut text_ctx,
    );
    assert!(
        out_high.primitives[1].size[0] > out_default.primitives[1].size[0],
        "gutter width should expand for 4-digit start_line"
    );

    // 2. line_numbers 支持软换行续行留空（None 不发射行号字形）。
    let wrapped_desc = CodeEditorDesc::new(rect, 3, 0)
        .with_lines(vec![
            "first line".to_owned(),
            "wrapped continuation".to_owned(),
            "second line".to_owned(),
        ])
        .with_line_numbers(vec![Some(10), None, Some(11)]);
    let wrapped_out = wrapped_desc.emit_laid_out(
        322,
        rect,
        ControlState::default(),
        &wrapped_desc.initial_state(),
        &mut text_ctx,
    );
    let gutter_right = wrapped_out.primitives[1].local_pos[0] + wrapped_out.primitives[1].size[0];
    let line_h = wrapped_desc.line_height;
    let line1_top = rect.origin.y + 6.0 + line_h;
    let line1_bot = line1_top + line_h;
    let line1_gutter_glyphs = wrapped_out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::Glyph
                && p.local_pos[0] + p.size[0] <= gutter_right
                && p.local_pos[1] >= line1_top
                && p.local_pos[1] < line1_bot
        })
        .count();
    assert_eq!(
        line1_gutter_glyphs, 0,
        "continuation line with None line_number must leave gutter blank"
    );

    // 3. 只读模式下源码切片切换时，sync_state 保留并钳制描述符传入的 cursor_line 而非硬置 0。
    let slice_a = vec!["line0".to_owned(), "line1".to_owned(), "line2".to_owned()];
    let desc_a = CodeEditorDesc::new(rect, slice_a.len(), 1)
        .with_lines(slice_a)
        .with_read_only(true);
    let mut state = desc_a.initial_state();
    assert_eq!(state.cursor_line, 1);

    let slice_b = vec![
        "new0".to_owned(),
        "new1".to_owned(),
        "new2".to_owned(),
        "new3".to_owned(),
    ];
    let desc_b = CodeEditorDesc::new(rect, slice_b.len(), 2)
        .with_lines(slice_b)
        .with_read_only(true);
    desc_b.sync_state(&mut state);
    assert_eq!(state.cursor_line, 2);

    // 传入越界 cursor_line 时应安全钳制到 max_line。
    let slice_c = vec!["short0".to_owned(), "short1".to_owned()];
    let desc_c = CodeEditorDesc::new(rect, slice_c.len(), 99)
        .with_lines(slice_c)
        .with_read_only(true);
    desc_c.sync_state(&mut state);
    assert_eq!(state.cursor_line, 1);
}

#[test]
fn shape_line_monospace_and_peer_widgets_use_monospace_shaping() {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 1. TextCtx::shape_line_monospace 对窄字符 '1' 与宽字符 '8' 保持完全一致的步进宽度。
    let r = Rect::new(0.0, 0.0, 200.0, 24.0);
    let q_ones = text_ctx.shape_line_monospace(
        "1111",
        r,
        13.0,
        400,
        unbound_widgets::ergonomics::AlignX::Left,
        unbound_widgets::ergonomics::AlignY::Middle,
    );
    let q_eights = text_ctx.shape_line_monospace(
        "8888",
        r,
        13.0,
        400,
        unbound_widgets::ergonomics::AlignX::Left,
        unbound_widgets::ergonomics::AlignY::Middle,
    );
    assert_eq!(q_ones.len(), 4);
    assert_eq!(q_eights.len(), 4);
    let step_ones = q_ones[3].rect.origin.x - q_ones[0].rect.origin.x;
    let step_eights = q_eights[3].rect.origin.x - q_eights[0].rect.origin.x;
    assert!(
        (step_ones - step_eights).abs() <= 1.0,
        "monospace digits must share identical advance: ones={step_ones}, eights={step_eights}"
    );

    // 2. HexViewDesc 三列（偏移/Hex/ASCII）走等宽塑形：不同字节行的列宽与起始对齐保持一致。
    let hex_rect = Rect::new(0.0, 0.0, 720.0, 140.0);
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(&[0x11; 16]);
    bytes.extend_from_slice(&[0x88; 16]);
    let hex_desc = HexViewDesc::new(hex_rect, HexDataSource::from_bytes(bytes));
    let hex_state = hex_desc.initial_state();
    let hex_out = hex_desc.emit_laid_out(
        330,
        hex_rect,
        ControlState::default(),
        &hex_state,
        &mut text_ctx,
    );
    let hex_glyphs: Vec<_> = hex_out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph)
        .collect();
    assert!(
        !hex_glyphs.is_empty(),
        "HexViewDesc should emit monospace glyphs"
    );

    // 3. TerminalViewDesc 与 CodeBlockDesc 行号槽正常走等宽塑形产出字形。
    let term_rect = Rect::new(0.0, 0.0, 500.0, 140.0);
    let term_desc = unbound_widgets::terminal_view::TerminalViewDesc::new(term_rect)
        .with_lines(vec!["row 1".to_owned(), "row 2".to_owned()])
        .with_line_numbers(true);
    let term_state = term_desc.initial_state();
    let term_out = term_desc.emit_laid_out(
        331,
        term_rect,
        ControlState::default(),
        &term_state,
        &mut text_ctx,
    );
    assert!(
        term_out
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Glyph)
    );

    let cb_rect = Rect::new(0.0, 0.0, 500.0, 140.0);
    let cb_desc =
        unbound_widgets::code_block::CodeBlockDesc::new(cb_rect, "let a = 1;\nlet b = 2;", "rust")
            .with_line_numbers(true);
    let cb_state = cb_desc.initial_state();
    let cb_out = cb_desc.emit_laid_out(
        332,
        cb_rect,
        ControlState::default(),
        &cb_state,
        &mut text_ctx,
    );
    assert!(
        cb_out
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Glyph)
    );
}

/// 按固定表返回指定行高亮片段的测试用高亮器。
struct TableHighlighter {
    rows: Vec<Vec<CodeHighlightSpan>>,
    calls: Arc<AtomicUsize>,
}

impl CodeHighlighter for TableHighlighter {
    fn highlight_line(&self, line_index: usize, _line: &str) -> Vec<CodeHighlightSpan> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.rows.get(line_index).cloned().unwrap_or_default()
    }
}

fn collect_glyph_token_counts(
    output: &unbound_widgets::WidgetOutput,
) -> std::collections::BTreeMap<u32, usize> {
    let mut counts = std::collections::BTreeMap::new();
    for prim in &output.primitives {
        if prim.prim_type() == PrimType::Glyph {
            *counts.entry(prim.fill_token_or_uv).or_insert(0) += 1;
        }
    }
    counts
}

#[test]
fn read_only_prehighlighted_spans_match_highlighter_and_guard_bounds() {
    let rect = Rect::new(0.0, 0.0, 640.0, 220.0);
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    let lines = vec![
        "fn compute(x: u32) -> u32 {".to_owned(),
        "    let msg = \"hello\"; // note".to_owned(),
        "    x + 42".to_owned(),
    ];
    let spans = vec![
        vec![
            CodeHighlightSpan {
                start_col: 0,
                end_col: 2,
                token: Token::PRIMARY,
            },
            CodeHighlightSpan {
                start_col: 3,
                end_col: 10,
                token: Token::ERROR,
            },
            CodeHighlightSpan {
                start_col: 14,
                end_col: 17,
                token: Token::WARNING,
            },
        ],
        vec![
            CodeHighlightSpan {
                start_col: 4,
                end_col: 7,
                token: Token::PRIMARY,
            },
            CodeHighlightSpan {
                start_col: 14,
                end_col: 21,
                token: Token::SUCCESS,
            },
            CodeHighlightSpan {
                start_col: 23,
                end_col: 30,
                token: Token::TEXT_SECONDARY,
            },
        ],
        vec![CodeHighlightSpan {
            start_col: 8,
            end_col: 10,
            token: Token::ACCENT,
        }],
    ];

    // 1. 通过外部高亮提供器渲染作为基准真值。
    let provider_calls = Arc::new(AtomicUsize::new(0));
    let provider_desc = CodeEditorDesc::new(rect, lines.len(), 0)
        .with_lines(lines.clone())
        .with_read_only(true)
        .with_highlighter(CodeHighlightProvider::new(TableHighlighter {
            rows: spans.clone(),
            calls: Arc::clone(&provider_calls),
        }));
    let provider_state = provider_desc.initial_state();
    let provider_out = provider_desc.emit_laid_out(
        401,
        rect,
        ControlState::default(),
        &provider_state,
        &mut text_ctx,
    );
    assert_eq!(provider_calls.load(Ordering::Relaxed), lines.len());

    // 2. 只读模式下直接传入预高亮片段，着色结果与高亮提供器完全一致。
    let pre_desc = CodeEditorDesc::new(rect, lines.len(), 0)
        .with_lines(lines)
        .with_read_only(true)
        .with_prehighlighted_spans(spans);
    let pre_state = pre_desc.initial_state();
    let pre_out = pre_desc.emit_laid_out(
        402,
        rect,
        ControlState::default(),
        &pre_state,
        &mut text_ctx,
    );

    assert_eq!(
        collect_glyph_token_counts(&pre_out),
        collect_glyph_token_counts(&provider_out),
        "prehighlighted token glyph counts should match CodeHighlightProvider output"
    );
    let pre_tokens = collect_glyph_tokens(&pre_out);
    assert!(pre_tokens.contains(&u32::from(Token::PRIMARY.raw())));
    assert!(pre_tokens.contains(&u32::from(Token::ERROR.raw())));
    assert!(pre_tokens.contains(&u32::from(Token::SUCCESS.raw())));
    assert!(pre_tokens.contains(&u32::from(Token::TEXT_SECONDARY.raw())));
    assert!(pre_tokens.contains(&u32::from(Token::ACCENT.raw())));

    // 3. 乱序、重叠、反转、越界与多字节 UTF-8 片段，以及行数短于 lines 时均安全防御不 panic。
    let edge_lines = vec!["let café = 1;".to_owned(), "plain trailing line".to_owned()];
    let edge_spans = vec![vec![
        // 越界片段
        CodeHighlightSpan {
            start_col: 99,
            end_col: 120,
            token: Token::TEXT_SECONDARY,
        },
        // 乱序且超出末尾的片段
        CodeHighlightSpan {
            start_col: 11,
            end_col: 40,
            token: Token::ACCENT,
        },
        // 反转区间（start_col > end_col）
        CodeHighlightSpan {
            start_col: 9,
            end_col: 4,
            token: Token::SUCCESS,
        },
        // 正常关键字与重叠区间
        CodeHighlightSpan {
            start_col: 0,
            end_col: 3,
            token: Token::PRIMARY,
        },
        CodeHighlightSpan {
            start_col: 2,
            end_col: 8,
            token: Token::WARNING,
        },
    ]];
    let edge_desc = CodeEditorDesc::new(rect, edge_lines.len(), 0)
        .with_lines(edge_lines)
        .with_read_only(true)
        .with_prehighlighted_spans(edge_spans);
    let edge_state = edge_desc.initial_state();
    let edge_out = edge_desc.emit_laid_out(
        403,
        rect,
        ControlState::default(),
        &edge_state,
        &mut text_ctx,
    );
    let edge_tokens = collect_glyph_tokens(&edge_out);
    assert!(edge_tokens.contains(&u32::from(Token::PRIMARY.raw())));
    assert!(edge_tokens.contains(&u32::from(Token::ACCENT.raw())));
}

#[test]
fn read_only_prehighlighted_scroll_slice_skips_rejoin_and_relex() {
    let rect = Rect::new(0.0, 0.0, 640.0, 180.0);
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    let highlighter_calls = Arc::new(AtomicUsize::new(0));
    let counting_provider = CodeHighlightProvider::new(TableHighlighter {
        rows: Vec::new(),
        calls: Arc::clone(&highlighter_calls),
    });

    // 初始视口切片（行 0..3）
    let slice_0 = vec![
        "fn step_a() {}".to_owned(),
        "let value = 10;".to_owned(),
        "// tail a".to_owned(),
    ];
    let spans_0 = vec![
        vec![CodeHighlightSpan {
            start_col: 0,
            end_col: 2,
            token: Token::PRIMARY,
        }],
        vec![CodeHighlightSpan {
            start_col: 12,
            end_col: 14,
            token: Token::ACCENT,
        }],
        vec![CodeHighlightSpan {
            start_col: 0,
            end_col: 9,
            token: Token::TEXT_SECONDARY,
        }],
    ];

    let desc_0 = CodeEditorDesc::new(rect, slice_0.len(), 1)
        .with_lines(slice_0)
        .with_cursor_col(4)
        .with_read_only(true)
        .with_highlighter(counting_provider.clone())
        .with_prehighlighted_spans(spans_0);

    let mut state = desc_0.initial_state();
    assert!(
        state.source.is_empty(),
        "read-only prehighlighted initial_state must not allocate joined source buffer"
    );
    assert_eq!(state.cursor_line, 1);
    assert_eq!(state.cursor_col, 4);

    let out_0 = desc_0.emit_laid_out(410, rect, ControlState::default(), &state, &mut text_ctx);
    assert_eq!(
        highlighter_calls.load(Ordering::Relaxed),
        0,
        "prehighlighted read-only emit must not invoke CodeHighlighter"
    );
    assert!(collect_glyph_tokens(&out_0).contains(&u32::from(Token::PRIMARY.raw())));

    // 连续滚动替换可见行切片（每次移动 1 行），验证零重拼与零重复词法高亮调用。
    let scroll_slices = [
        (
            vec![
                "let value = 10;".to_owned(),
                "// tail a".to_owned(),
                "const STR = \"ok\";".to_owned(),
            ],
            vec![
                vec![CodeHighlightSpan {
                    start_col: 12,
                    end_col: 14,
                    token: Token::ACCENT,
                }],
                vec![CodeHighlightSpan {
                    start_col: 0,
                    end_col: 9,
                    token: Token::TEXT_SECONDARY,
                }],
                vec![CodeHighlightSpan {
                    start_col: 12,
                    end_col: 16,
                    token: Token::SUCCESS,
                }],
            ],
            2usize,
            99usize,
            Token::SUCCESS,
        ),
        (
            vec![
                "// tail a".to_owned(),
                "const STR = \"ok\";".to_owned(),
                "fn step_b() {}".to_owned(),
            ],
            vec![
                vec![CodeHighlightSpan {
                    start_col: 0,
                    end_col: 9,
                    token: Token::TEXT_SECONDARY,
                }],
                vec![CodeHighlightSpan {
                    start_col: 12,
                    end_col: 16,
                    token: Token::SUCCESS,
                }],
                vec![CodeHighlightSpan {
                    start_col: 3,
                    end_col: 9,
                    token: Token::ERROR,
                }],
            ],
            99usize,
            2usize,
            Token::ERROR,
        ),
    ];

    for (step_idx, (lines, spans, req_line, req_col, expected_token)) in
        scroll_slices.into_iter().enumerate()
    {
        let expected_max_line = lines.len().saturating_sub(1);
        let expected_line = req_line.min(expected_max_line);
        let expected_col = req_col.min(lines[expected_line].chars().count());

        let desc = CodeEditorDesc::new(rect, lines.len(), req_line)
            .with_lines(lines)
            .with_cursor_col(req_col)
            .with_read_only(true)
            .with_start_line(10 + step_idx)
            .with_highlighter(counting_provider.clone())
            .with_prehighlighted_spans(spans);

        desc.sync_state(&mut state);
        assert!(
            state.source.is_empty(),
            "read-only prehighlighted sync_state must not rejoin lines into state.source"
        );
        assert_eq!(state.cursor_line, expected_line);
        assert_eq!(state.cursor_col, expected_col);

        let out = desc.emit_laid_out(
            411 + step_idx as u64,
            rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        assert_eq!(
            highlighter_calls.load(Ordering::Relaxed),
            0,
            "scrolling prehighlighted slices must keep CodeHighlighter call count at 0"
        );
        assert!(
            collect_glyph_tokens(&out).contains(&u32::from(expected_token.raw())),
            "updated slice prehighlighted token should be emitted"
        );
    }
}

#[test]
fn prehighlighted_spans_fall_back_when_editable_or_absent() {
    let rect = Rect::new(0.0, 0.0, 640.0, 180.0);
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    let lines = vec!["let a = 1;".to_owned(), "let b = 2;".to_owned()];
    let spans = vec![
        vec![CodeHighlightSpan {
            start_col: 0,
            end_col: 3,
            token: Token::PRIMARY,
        }],
        vec![CodeHighlightSpan {
            start_col: 0,
            end_col: 3,
            token: Token::PRIMARY,
        }],
    ];

    // 1. 可编辑态（read_only == false）即使传入 prehighlighted_spans，也回退到既有 source 与高亮提供器路径。
    let editable_calls = Arc::new(AtomicUsize::new(0));
    let editable_desc = CodeEditorDesc::new(rect, lines.len(), 0)
        .with_lines(lines.clone())
        .with_read_only(false)
        .with_highlighter(CodeHighlightProvider::new(TableHighlighter {
            rows: spans.clone(),
            calls: Arc::clone(&editable_calls),
        }))
        .with_prehighlighted_spans(spans.clone());
    let editable_state = editable_desc.initial_state();
    assert_eq!(editable_state.source, "let a = 1;\nlet b = 2;");
    let _ = editable_desc.emit_laid_out(
        420,
        rect,
        ControlState::default(),
        &editable_state,
        &mut text_ctx,
    );
    assert_eq!(
        editable_calls.load(Ordering::Relaxed),
        lines.len(),
        "editable mode must keep using CodeHighlightProvider instead of prehighlighted_spans"
    );

    // 2. 从只读预高亮平滑切换回常规只读模式（未提供 prehighlighted_spans）时，自动补全 source 并恢复高亮提供器调用。
    let fallback_calls = Arc::new(AtomicUsize::new(0));
    let fallback_provider = CodeHighlightProvider::new(TableHighlighter {
        rows: spans.clone(),
        calls: Arc::clone(&fallback_calls),
    });
    let pre_desc = CodeEditorDesc::new(rect, lines.len(), 0)
        .with_lines(lines.clone())
        .with_read_only(true)
        .with_highlighter(fallback_provider.clone())
        .with_prehighlighted_spans(spans);
    let mut state = pre_desc.initial_state();
    assert!(state.source.is_empty());

    let plain_ro_desc = CodeEditorDesc::new(rect, lines.len(), 0)
        .with_lines(lines.clone())
        .with_read_only(true)
        .with_highlighter(fallback_provider);
    plain_ro_desc.sync_state(&mut state);
    assert_eq!(state.source, "let a = 1;\nlet b = 2;");
    let _ = plain_ro_desc.emit_laid_out(421, rect, ControlState::default(), &state, &mut text_ctx);
    assert_eq!(
        fallback_calls.load(Ordering::Relaxed),
        lines.len(),
        "read-only mode without prehighlighted_spans must keep invoking CodeHighlightProvider"
    );
}

#[test]
fn soft_wrap_renders_sublines_empty_continuation_gutter_and_locks_horizontal_scroll() {
    let rect = Rect::new(0.0, 0.0, 180.0, 220.0);
    let long_line = "abcdefghijklmnopqrstuvwxyz0123456789";
    let doc: Arc<str> = Arc::from(format!("{long_line}\nshort"));
    let wrap_desc = CodeEditorDesc::new(rect, 2, 0)
        .with_source_epoch(10)
        .with_initial_source(Arc::clone(&doc))
        .with_wrap_mode(SoftWrapMode::Grapheme)
        .with_scroll(Vec2::new(64.0, 0.0));
    assert!(!wrap_desc.shows_horizontal_scrollbar());

    let mut state = wrap_desc.initial_state();
    assert_eq!(state.scroll_x, 0.0);

    // 软换行模式下横向滚轮被忽略且 scroll_x 恒锁为 0.0。
    let wheel_changed = wrap_desc
        .reduce(
            &mut state,
            rect,
            &unbound_widgets::ergonomics::WidgetInputEvent::Wheel {
                delta: Vec2::new(-3.0, 0.0),
            },
            &unbound_widgets::WidgetReduceCtx::default(),
        )
        .is_consumed();
    assert!(!wheel_changed);
    assert_eq!(state.scroll_x, 0.0);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);
    let out = wrap_desc.emit_laid_out(
        501,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );

    // 检查行号槽字形（Token::TEXT_SECONDARY）仅出现在逻辑行首条子行，续行行号槽留空。
    let gutter_w = wrap_desc.effective_gutter_width(rect.width(), 2);
    let gutter_ys: BTreeSet<i32> = out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::Glyph
                && p.fill_token_or_uv == Token::TEXT_SECONDARY.index() as u32
                && p.local_pos[0] < rect.origin.x + gutter_w
        })
        .map(|p| (p.local_pos[1] / 2.0).round() as i32)
        .collect();
    // 2 个逻辑行（首行被折成多条视觉子行），但行号槽只有 2 个不同 Y 行带。
    assert_eq!(
        gutter_ys.len(),
        2,
        "expected only 2 gutter row bands for 2 logical lines, got {gutter_ys:?}"
    );

    // 文本字形应分布在 >= 3 条不同 Y 行带上（证明长行已折成多条视觉子行）。
    let text_ys: BTreeSet<i32> = out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph && p.local_pos[0] >= rect.origin.x + gutter_w)
        .map(|p| (p.local_pos[1] / 10.0).round() as i32)
        .collect();
    assert!(
        text_ys.len() >= 3,
        "expected wrapped text across >= 3 visual rows, got {text_ys:?}"
    );

    // 关闭软换行后恢复水平滚动条可见性与横向滚轮滚动能力。
    let unwrap_desc = wrap_desc.clone().with_wrap_mode(SoftWrapMode::Off);
    assert!(unwrap_desc.shows_horizontal_scrollbar());
    unwrap_desc.sync_state(&mut state);
    assert!(
        unwrap_desc
            .reduce(
                &mut state,
                rect,
                &unbound_widgets::ergonomics::WidgetInputEvent::Wheel {
                    delta: Vec2::new(-2.0, 0.0),
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert!(state.scroll_x > 0.0);
}

#[test]
fn soft_wrap_vertical_navigation_maintains_preferred_visual_col_and_clears_on_horizontal_or_edit() {
    use unbound_input::{KeyChord, KeyName};
    use unbound_widgets::ergonomics::WidgetInputEvent;

    let rect = Rect::new(0.0, 0.0, 180.0, 120.0);
    // 构造长行 + 短行 + 长行，测试纵向穿行时目标视觉列保持。
    let doc: Arc<str> = Arc::from(format!(
        "{}\nab\n{}",
        "0123456789abcdefghij0123456789", "ABCDEFGHIJ0123456789ABCDEFGHIJ"
    ));
    let desc = CodeEditorDesc::new(rect, 3, 0)
        .with_source_epoch(20)
        .with_initial_source(doc)
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let mut state = desc.initial_state();
    let max_cols = desc.effective_wrap_max_cols(rect.width(), state.line_count());
    assert!(
        (6..20).contains(&max_cols),
        "unexpected max_cols={max_cols}"
    );

    // 将光标放到第 0 行第 5 列（视觉子行 0，视觉列 5）。
    state.move_cursor_to(0, 5, false);
    let key = |name: &'static str| {
        WidgetInputEvent::KeyDown(KeyChord {
            key: KeyName::Named(name),
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
        })
    };

    // 首次 ArrowDown 应留在逻辑行 0 的第 2 条视觉子行，列偏移 = max_cols + 5，且记住 preferred_visual_col = 5。
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &key("ArrowDown"),
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(state.cursor_line, 0);
    assert_eq!(state.cursor_col, max_cols + 5);
    assert_eq!(state.preferred_visual_col, Some(5));

    // 连续向下穿过短行 "ab"（逻辑行 1）到达逻辑行 2 首子行时，仍恢复到列 5。
    let subs_line0 = state
        .ensure_wrap_layout(max_cols, SoftWrapStrategy::Grapheme)
        .visual_row_count(0);
    for _ in 1..subs_line0 {
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &key("ArrowDown"),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
    }
    // 现在落在逻辑行 1 ("ab")，列被钳制为 2，但 preferred_visual_col 依然保持 Some(5)。
    assert_eq!(state.cursor_line, 1);
    assert_eq!(state.cursor_col, 2);
    assert_eq!(state.preferred_visual_col, Some(5));

    // 再按一次 ArrowDown 进入逻辑行 2，应恢复至列 5！
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &key("ArrowDown"),
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(state.cursor_line, 2);
    assert_eq!(state.cursor_col, 5);
    assert_eq!(state.preferred_visual_col, Some(5));

    // PageUp / PageDown 同样按视觉行步进并保持 preferred_visual_col。
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &key("PageUp"),
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(state.preferred_visual_col, Some(5));
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &key("PageDown"),
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(state.preferred_visual_col, Some(5));

    // 横向移动清空 preferred_visual_col。
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &key("ArrowRight"),
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(state.preferred_visual_col, None);

    // 再次建立 preferred_visual_col 后输入文本编辑也应清空。
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &key("ArrowUp"),
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert!(state.preferred_visual_col.is_some());
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::TextInput("X".to_owned()),
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(state.preferred_visual_col, None);
}

#[test]
fn soft_wrap_home_end_two_stage_vs_unwrapped_direct_jump() {
    use unbound_input::{KeyChord, KeyName};
    use unbound_widgets::ergonomics::WidgetInputEvent;

    let rect = Rect::new(0.0, 0.0, 180.0, 140.0);
    let long_line = "0123456789abcdefghijklmnopqrstuvwxyz0123456789";
    let wrap_desc = CodeEditorDesc::new(rect, 1, 0)
        .with_source_epoch(30)
        .with_initial_source(Arc::from(long_line))
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let mut state = wrap_desc.initial_state();
    let max_cols = wrap_desc.effective_wrap_max_cols(rect.width(), 1);
    let subs = state
        .ensure_wrap_layout(max_cols, SoftWrapStrategy::Grapheme)
        .sub_lines(0)
        .to_vec();
    assert!(
        subs.len() >= 3,
        "need at least 3 wrapped sublines, got {}",
        subs.len()
    );

    let key = |name: &'static str| {
        WidgetInputEvent::KeyDown(KeyChord {
            key: KeyName::Named(name),
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
        })
    };

    // 光标位于第 1 条续行中间。
    let mid_col = subs[1].char_start + 2;
    state.move_cursor_to(0, mid_col, false);

    // 首次 Home -> 跳当前视觉子行首；再按 Home -> 跳逻辑行首 0。
    assert!(
        wrap_desc
            .reduce(
                &mut state,
                rect,
                &key("Home"),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.cursor_col, subs[1].char_start);
    assert!(
        wrap_desc
            .reduce(
                &mut state,
                rect,
                &key("Home"),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.cursor_col, 0);

    // 回到第 1 条续行中间：首次 End -> 跳当前视觉子行尾；再按 End -> 跳逻辑行尾。
    state.move_cursor_to(0, mid_col, false);
    assert!(
        wrap_desc
            .reduce(
                &mut state,
                rect,
                &key("End"),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.cursor_col, subs[1].char_end);
    assert!(
        wrap_desc
            .reduce(
                &mut state,
                rect,
                &key("End"),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.cursor_col, long_line.chars().count());

    // 关闭软换行时，Home / End 直跳逻辑行首 / 尾。
    let unwrap_desc = wrap_desc.clone().with_wrap_mode(SoftWrapMode::Off);
    state.move_cursor_to(0, mid_col, false);
    assert!(
        unwrap_desc
            .reduce(
                &mut state,
                rect,
                &key("Home"),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.cursor_col, 0);
    state.move_cursor_to(0, mid_col, false);
    assert!(
        unwrap_desc
            .reduce(
                &mut state,
                rect,
                &key("End"),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.cursor_col, long_line.chars().count());
}

#[test]
fn soft_wrap_pointer_click_drag_selection_and_cross_subline_search_highlights() {
    use unbound_widgets::code_editor::monospace_col_advance;
    use unbound_widgets::ergonomics::WidgetInputEvent;

    let rect = Rect::new(0.0, 0.0, 180.0, 220.0);
    let long_line = "aaaaaabbbbbbccccccddddddeeeeeeffffff";
    let desc = CodeEditorDesc::new(rect, 1, 0)
        .with_source_epoch(40)
        .with_initial_source(Arc::from(long_line))
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let mut state = desc.initial_state();
    let max_cols = desc.effective_wrap_max_cols(rect.width(), 1);
    let subs = state
        .ensure_wrap_layout(max_cols, SoftWrapStrategy::Grapheme)
        .sub_lines(0)
        .to_vec();
    assert!(subs.len() >= 3);

    let gutter_w = desc.effective_gutter_width(rect.width(), 1);
    let text_x = rect.origin.x + gutter_w + desc.effective_text_gap_x();
    let col_w = monospace_col_advance(desc.effective_font_size());
    let line_h = desc.effective_line_height_for_rect(rect.height());
    let pad_y = desc.effective_padding_y();

    // 点击第 1 条续行（视觉行 1）第 3 列，验证命中落点为 (0, subs[1].char_start + 3)。
    let p_start = Vec2::new(text_x + col_w * 3.1, rect.origin.y + pad_y + line_h + 4.0);
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: p_start,
                click_count: 1,
                shift: false,
            },
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(state.cursor_line, 0);
    assert_eq!(state.cursor_col, subs[1].char_start + 3);

    // 拖拽到第 2 条续行（视觉行 2）第 4 列，验证跨子行选区与多条 SELECTION 渲染条带。
    let p_end = Vec2::new(
        text_x + col_w * 4.1,
        rect.origin.y + pad_y + line_h * 2.0 + 4.0,
    );
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag { pos: p_end },
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                pos: p_end,
                button: unbound_input::PointerButton::Left
            },
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(
        state.selection,
        Some(((0, subs[1].char_start + 3), (0, subs[2].char_start + 4)))
    );

    // 注入跨越 sub0->sub1 的 active_match 与 sub1->sub2 的普通 search_match。
    let m0_start = subs[0].char_end.saturating_sub(2);
    let m0_end = subs[1].char_start + 2;
    let m1_start = subs[1].char_end.saturating_sub(2);
    let m1_end = subs[2].char_start + 2;
    state.search_matches = vec![(0, m0_start, m0_end), (0, m1_start, m1_end)];
    state.active_match = Some(0);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);
    let out = desc.emit_laid_out(
        502,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );

    // active_match 跨 2 条视觉子行 -> 应发射 2 条 Token::WARNING 条带。
    let active_match_strips: Vec<_> = out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == Token::WARNING.index() as u32
        })
        .collect();
    assert_eq!(
        active_match_strips.len(),
        2,
        "active search match spanning 2 wrapped sublines should emit 2 WARNING strips"
    );

    // 跨子行选区（2 条子行）+ 普通查找命中（2 条子行）-> Token::SELECTION 非透明条带至少 4 条。
    let selection_strips: Vec<_> = out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == Token::SELECTION.index() as u32
                && p.size[0] > 0.0
        })
        .collect();
    assert!(
        selection_strips.len() >= 4,
        "expected >= 4 SELECTION strips (2 drag selection + 2 non-active match), got {}",
        selection_strips.len()
    );
}

#[test]
fn code_editor_reports_precise_clamped_ime_cursor_area_in_both_wrap_modes() {
    use unbound_input::TextInputMode;

    let rect = Rect::new(20.0, 30.0, 200.0, 120.0);
    let long_line = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let doc: Arc<str> = Arc::from(format!(
        "{long_line}\nsecond line\nthird line\nfourth line\nfifth line\nsixth line\nseventh line\neighth line"
    ));

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 1. 软换行关闭模式：cursor_area 应上报精确的 (caret_x, cursor_y, 2.0, line_h)，而非整个 rect。
    let unwrapped_desc = CodeEditorDesc::new(rect, 8, 0)
        .with_source_epoch(60)
        .with_initial_source(Arc::clone(&doc))
        .with_wrap_mode(SoftWrapMode::Off);
    let mut state = unwrapped_desc.initial_state();
    let line_h = unwrapped_desc.effective_line_height_for_rect(rect.height());
    let gutter_w = unwrapped_desc.effective_gutter_width(rect.width(), state.line_count());
    let clip_left = rect.origin.x + gutter_w + unwrapped_desc.effective_clip_inset();
    let clip_right = (rect.max().x - unwrapped_desc.effective_clip_inset()).max(clip_left);

    state.move_cursor_to(0, 2, false);
    let out_col2 = unwrapped_desc.emit_laid_out(
        601,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );
    let TextInputMode::Active {
        cursor_area: Some(area_col2),
        ..
    } = out_col2.text_input_mode
    else {
        panic!("expected Active TextInputMode with cursor_area");
    };
    assert_eq!(area_col2[2], 2.0);
    assert!((area_col2[3] - line_h).abs() < 1e-3);
    assert!(area_col2[0] >= clip_left && area_col2[0] + 2.0 <= clip_right + 1e-3);
    assert!(area_col2[1] >= rect.origin.y && area_col2[1] + area_col2[3] <= rect.max().y + 1e-3);

    // 向右移动光标，cursor_area.x 严格递增。
    state.move_cursor_to(0, 8, false);
    let out_col8 = unwrapped_desc.emit_laid_out(
        602,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );
    let TextInputMode::Active {
        cursor_area: Some(area_col8),
        ..
    } = out_col8.text_input_mode
    else {
        panic!("expected Active TextInputMode with cursor_area");
    };
    assert!(
        area_col8[0] > area_col2[0],
        "cursor_area.x should move right when cursor_col increases: {area_col2:?} -> {area_col8:?}"
    );
    assert!((area_col8[1] - area_col2[1]).abs() < 1e-3);

    // 当光标滚出视口外时，cursor_area 仍被严格钳位在编辑器可见裁剪区内。
    state.move_cursor_to(7, 50, false);
    state.scroll_y = 0.0;
    state.scroll_x = 0.0;
    let out_offscreen = unwrapped_desc.emit_laid_out(
        603,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );
    let TextInputMode::Active {
        cursor_area: Some(area_clamped),
        ..
    } = out_offscreen.text_input_mode
    else {
        panic!("expected Active TextInputMode with cursor_area");
    };
    assert!(
        area_clamped[0] >= clip_left - 1e-3
            && area_clamped[0] + area_clamped[2] <= clip_right + 1e-3,
        "clamped X out of clip bounds: {area_clamped:?}, clip=[{clip_left}, {clip_right}]"
    );
    assert!(
        area_clamped[1] >= rect.origin.y - 1e-3
            && area_clamped[1] + area_clamped[3] <= rect.max().y + 1e-3,
        "clamped Y out of rect bounds: {area_clamped:?}, rect={rect:?}"
    );

    // 2. 软换行开启模式：位于折行续行的光标应上报对应视觉子行纵坐标。
    let wrapped_desc = unwrapped_desc
        .clone()
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let mut wstate = wrapped_desc.initial_state();
    let max_cols = wrapped_desc.effective_wrap_max_cols(rect.width(), wstate.line_count());
    let subs = wstate
        .ensure_wrap_layout(max_cols, SoftWrapStrategy::Grapheme)
        .sub_lines(0)
        .to_vec();
    assert!(
        subs.len() >= 3,
        "expected long line to wrap into >= 3 sublines"
    );

    wstate.move_cursor_to(0, 2, false);
    let out_sub0 = wrapped_desc.emit_laid_out(
        604,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &wstate,
        &mut text_ctx,
    );
    let TextInputMode::Active {
        cursor_area: Some(area_sub0),
        ..
    } = out_sub0.text_input_mode
    else {
        panic!("expected Active TextInputMode with cursor_area");
    };

    wstate.move_cursor_to(0, subs[1].char_start + 2, false);
    let out_sub1 = wrapped_desc.emit_laid_out(
        605,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &wstate,
        &mut text_ctx,
    );
    let TextInputMode::Active {
        cursor_area: Some(area_sub1),
        ..
    } = out_sub1.text_input_mode
    else {
        panic!("expected Active TextInputMode with cursor_area");
    };
    assert_eq!(area_sub1[2], 2.0);
    assert!(
        (area_sub1[1] - area_sub0[1] - line_h).abs() < 1e-2,
        "wrapped continuation subline cursor_area.y should advance by 1 line_h: sub0={area_sub0:?}, sub1={area_sub1:?}, line_h={line_h}"
    );
}

#[test]
fn soft_wrap_ime_preedit_wraps_across_sublines_and_restores_without_viewport_jump() {
    use unbound_input::TextInputMode;
    use unbound_widgets::ergonomics::WidgetInputEvent;

    let rect = Rect::new(0.0, 0.0, 180.0, 180.0);
    let doc: Arc<str> = Arc::from("line0\nline1\n0123456789\nline3\nline4\nline5");
    let desc = CodeEditorDesc::new(rect, 6, 2)
        .with_source_epoch(70)
        .with_initial_source(doc)
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let mut state = desc.initial_state();
    state.move_cursor_to(2, 10, false);
    state.scroll_y = 12.0;
    let initial_scroll_y = state.scroll_y;

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    let baseline_out = desc.emit_laid_out(
        701,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );
    let TextInputMode::Active {
        cursor_area: Some(baseline_area),
        ..
    } = baseline_out.text_input_mode
    else {
        panic!("expected Active TextInputMode");
    };

    // 注入足够长的 CJK 预编辑串，强制当前行局部虚拟重折行至多条视觉子行。
    let preedit_text = "\u{4f60}\u{597d}\u{4e16}\u{754c}\u{6d4b}\u{8bd5}\u{9884}\u{7f16}\u{8f91}\u{6587}\u{672c}\u{6298}\u{884c}";
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::ImePreedit {
                text: preedit_text.to_owned(),
                cursor: Some(preedit_text.len()),
            },
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    let preedit_out = desc.emit_laid_out(
        702,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );

    // 跨子行预编辑应发射 >= 2 条不同 Y 坐标的 PREEDIT_UNDERLINE 图元。
    let ul_ys: BTreeSet<i32> = preedit_out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == Token::PREEDIT_UNDERLINE.index() as u32
        })
        .map(|p| p.local_pos[1].round() as i32)
        .collect();
    assert!(
        ul_ys.len() >= 2,
        "expected wrapped IME preedit underline across >= 2 sublines, got {ul_ys:?}"
    );

    // 上报的 cursor_area 应跟随虚拟折行后的组合光标下移至后续视觉子行。
    let TextInputMode::Active {
        cursor_area: Some(preedit_area),
        ..
    } = preedit_out.text_input_mode
    else {
        panic!("expected Active TextInputMode during preedit");
    };
    assert_eq!(preedit_area[2], 2.0);
    assert!(
        preedit_area[1] > baseline_area[1],
        "cursor_area.y should move down onto wrapped preedit subline: baseline={baseline_area:?}, preedit={preedit_area:?}"
    );

    // 取消 IME 预编辑：平滑回退至原布局，无下划线残留且视口不向上跳动。
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::ImeCancel,
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert_eq!(
        state.scroll_y, initial_scroll_y,
        "ImeCancel must not cause viewport jump"
    );
    let cancel_out = desc.emit_laid_out(
        703,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );
    let remaining_ul = cancel_out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == Token::PREEDIT_UNDERLINE.index() as u32
        })
        .count();
    assert_eq!(
        remaining_ul, 0,
        "ImeCancel must clear all PREEDIT_UNDERLINE primitives"
    );
    let TextInputMode::Active {
        cursor_area: Some(cancel_area),
        ..
    } = cancel_out.text_input_mode
    else {
        panic!("expected Active TextInputMode after cancel");
    };
    assert!((cancel_area[1] - baseline_area[1]).abs() < 1e-3);

    // 再次预编辑并提交：提交后内容写入源码、清空预编辑下划线，视口不异常跳动。
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::ImePreedit {
                text: preedit_text.to_owned(),
                cursor: Some(preedit_text.len()),
            },
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert!(
        desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::ImeCommit(preedit_text.to_owned()),
            &unbound_widgets::WidgetReduceCtx::default()
        )
        .is_consumed()
    );
    assert!(state.source.contains(preedit_text));
    assert!(state.ime_preedit.is_none());
    assert!(
        state.scroll_y >= initial_scroll_y,
        "ImeCommit must not jump scroll_y above initial viewport: before={initial_scroll_y}, after={}",
        state.scroll_y
    );
    let commit_out = desc.emit_laid_out(
        704,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );
    let commit_ul = commit_out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == Token::PREEDIT_UNDERLINE.index() as u32
        })
        .count();
    assert_eq!(
        commit_ul, 0,
        "ImeCommit must clear all PREEDIT_UNDERLINE primitives"
    );
}

#[test]
fn soft_wrap_static_frames_and_layout_width_mismatch_never_rebuild_per_frame() {
    use unbound_widgets::ergonomics::WidgetInputEvent;

    let layout_rect = Rect::new(0.0, 0.0, 200.0, 160.0);
    let doc: Arc<str> =
        Arc::from("abcdefghijklmnopqrstuvwxyz0123456789\nsecond_long_line_0123456789abcdef\nshort");

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 场景 A：描述符宽度与布局实测宽度一致 -> sync_state 预热一次，连续静帧零重建。
    let desc_same = CodeEditorDesc::new(layout_rect, 3, 0)
        .with_source_epoch(81)
        .with_initial_source(Arc::clone(&doc))
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let mut state_a = desc_same.initial_state();
    desc_same.sync_state(&mut state_a);
    assert_eq!(state_a.wrap_layout_build_count(), 1);
    assert!(state_a.cached_wrap_layout().is_some());
    for i in 0..5u64 {
        desc_same.sync_state(&mut state_a);
        let _ = desc_same.emit_laid_out(
            810 + i,
            layout_rect,
            ControlState::default(),
            &state_a,
            &mut text_ctx,
        );
    }
    assert_eq!(
        state_a.wrap_layout_build_count(),
        1,
        "static frames with matching rect width must never rebuild SoftWrapLayout"
    );

    // 单行输入后再次渲染静帧，仍走增量局部重折行，总全量构建次数维持 1。
    assert!(
        desc_same
            .reduce(
                &mut state_a,
                layout_rect,
                &WidgetInputEvent::TextInput("Z".to_owned()),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    let _ = desc_same.emit_laid_out(
        819,
        layout_rect,
        ControlState::default(),
        &state_a,
        &mut text_ctx,
    );
    assert_eq!(
        state_a.wrap_layout_build_count(),
        1,
        "single-line edit followed by emit_laid_out must remain incremental"
    );

    // 场景 B：声明式构建传入 Rect::ZERO，真实布局宽度在 emit_laid_out 才确定 -> 仅首帧构建一次，后续静帧零重建。
    let desc_zero = CodeEditorDesc::new(Rect::ZERO, 3, 0)
        .with_source_epoch(82)
        .with_initial_source(doc)
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let mut state_b = desc_zero.initial_state();
    for i in 0..5u64 {
        desc_zero.sync_state(&mut state_b);
        let _ = desc_zero.emit_laid_out(
            820 + i,
            layout_rect,
            ControlState::default(),
            &state_b,
            &mut text_ctx,
        );
    }
    assert_eq!(
        state_b.wrap_layout_build_count(),
        1,
        "static frames with Rect::ZERO desc and layout-assigned rect must cache after first build"
    );
}

#[test]
fn same_source_epoch_syncs_explicit_with_search_matches_without_breaking_internal_find() {
    let rect = Rect::new(0.0, 0.0, 180.0, 180.0);
    let long_line = "alpha_beta_gamma_delta_epsilon_zeta_eta_theta";
    let doc: Arc<str> = Arc::from(long_line);

    let base_desc = CodeEditorDesc::new(rect, 1, 0)
        .with_source_epoch(88)
        .with_initial_source(doc)
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let mut state = base_desc.initial_state();
    base_desc.sync_state(&mut state);

    // 1. 宿主未调用 with_search_matches 时，同代际 sync_state 不应覆写内部 state.find() 结果。
    assert_eq!(state.find("alpha"), 1);
    base_desc.sync_state(&mut state);
    assert_eq!(state.search_matches, vec![(0, 0, 5)]);
    assert_eq!(state.active_match, Some(0));

    // 2. 宿主在同 source_epoch 下显式通过 with_search_matches 注入跨子行查找高亮，应立即生效并渲染。
    let max_cols = base_desc.effective_wrap_max_cols(rect.width(), 1);
    let subs = state
        .ensure_wrap_layout(max_cols, SoftWrapStrategy::Grapheme)
        .sub_lines(0)
        .to_vec();
    assert!(subs.len() >= 2, "need >= 2 wrapped sublines");
    let m_start = subs[0].char_end.saturating_sub(2);
    let m_end = subs[1].char_start + 2;
    let host_search_desc = base_desc
        .clone()
        .with_search_matches(vec![(0, m_start, m_end)], Some(0));
    host_search_desc.sync_state(&mut state);
    assert_eq!(state.search_matches, vec![(0, m_start, m_end)]);
    assert_eq!(state.active_match, Some(0));

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);
    let out =
        host_search_desc.emit_laid_out(880, rect, ControlState::default(), &state, &mut text_ctx);
    let warning_strips = out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == Token::WARNING.index() as u32
        })
        .count();
    assert_eq!(
        warning_strips, 2,
        "host-injected active search match spanning 2 wrapped sublines should emit 2 WARNING strips"
    );

    // 3. 宿主在同 source_epoch 下显式传入空列表清空查找高亮，应立即清空。
    let clear_desc = base_desc.with_search_matches(Vec::new(), None);
    clear_desc.sync_state(&mut state);
    assert!(state.search_matches.is_empty());
    assert_eq!(state.active_match, None);
    let cleared_out =
        clear_desc.emit_laid_out(881, rect, ControlState::default(), &state, &mut text_ctx);
    let remaining_warning = cleared_out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == Token::WARNING.index() as u32
        })
        .count();
    assert_eq!(remaining_warning, 0);
}

#[test]
fn word_wrap_mode_renders_navigates_selects_and_wraps_english_ime_preedit() {
    use unbound_input::{KeyChord, KeyName, TextInputMode};
    use unbound_widgets::code_editor::monospace_col_advance;
    use unbound_widgets::ergonomics::WidgetInputEvent;

    let rect = Rect::new(0.0, 0.0, 180.0, 220.0);
    let line0 = "hello world alpha/beta-gamma delta";
    let doc: Arc<str> = Arc::from(format!("{line0}\nshort"));
    let word_desc = CodeEditorDesc::new(rect, 2, 0)
        .with_source_epoch(90)
        .with_initial_source(Arc::clone(&doc))
        .with_wrap_mode(SoftWrapMode::Word);
    assert!(!word_desc.shows_horizontal_scrollbar());

    let mut state = word_desc.initial_state();
    word_desc.sync_state(&mut state);
    assert_eq!(state.wrap_strategy(), SoftWrapStrategy::Word);

    let max_cols = word_desc.effective_wrap_max_cols(rect.width(), state.line_count());
    let word_subs = state
        .ensure_wrap_layout(max_cols, SoftWrapStrategy::Word)
        .sub_lines(0)
        .to_vec();
    let grapheme_subs =
        unbound_widgets::soft_wrap::wrap_line_str(line0, max_cols, 4, SoftWrapStrategy::Grapheme);
    assert!(word_subs.len() >= 3, "expected >= 3 word-wrapped sublines");
    assert_ne!(
        word_subs, grapheme_subs,
        "word wrap sublines should differ from grapheme hard-cut on English sentence"
    );

    // 1. 渲染校验：2 个逻辑行行号槽仅出现 2 个 Y 行带，正文分布在 >= 4 个 Y 行带。
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);
    let out = word_desc.emit_laid_out(
        901,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );
    let gutter_w = word_desc.effective_gutter_width(rect.width(), 2);
    let gutter_ys: BTreeSet<i32> = out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::Glyph
                && p.fill_token_or_uv == Token::TEXT_SECONDARY.index() as u32
                && p.local_pos[0] < rect.origin.x + gutter_w
        })
        .map(|p| (p.local_pos[1] / 2.0).round() as i32)
        .collect();
    assert_eq!(gutter_ys.len(), 2);

    let text_ys: BTreeSet<i32> = out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph && p.local_pos[0] >= rect.origin.x + gutter_w)
        .map(|p| (p.local_pos[1] / 10.0).round() as i32)
        .collect();
    assert!(text_ys.len() >= 4);

    // 2. 纵向导航校验：ArrowDown 沿 Word 策略子行步进，落点位于 word_subs[1]。
    let key = |name: &'static str| {
        WidgetInputEvent::KeyDown(KeyChord {
            key: KeyName::Named(name),
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
        })
    };
    state.move_cursor_to(0, 2, false);
    assert!(
        word_desc
            .reduce(
                &mut state,
                rect,
                &key("ArrowDown"),
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.cursor_line, 0);
    assert_eq!(state.cursor_col, word_subs[1].char_start + 2);
    assert_eq!(state.preferred_visual_col, Some(2));

    // 3. 点击与拖拽选区校验：在 Word 策略第 1、第 2 视觉子行间拖拽选区。
    let text_x = rect.origin.x + gutter_w + word_desc.effective_text_gap_x();
    let col_w = monospace_col_advance(word_desc.effective_font_size());
    let line_h = word_desc.effective_line_height_for_rect(rect.height());
    let pad_y = word_desc.effective_padding_y();
    let p_start = Vec2::new(text_x + col_w * 1.1, rect.origin.y + pad_y + line_h + 4.0);
    let p_end = Vec2::new(
        text_x + col_w * 3.1,
        rect.origin.y + pad_y + line_h * 2.0 + 4.0,
    );
    assert!(
        word_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: p_start,
                    click_count: 1,
                    shift: false,
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.cursor_col, word_subs[1].char_start + 1);
    assert!(
        word_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDrag { pos: p_end },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert!(
        word_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerUp {
                    pos: p_end,
                    button: unbound_input::PointerButton::Left
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(
        state.selection,
        Some((
            (0, word_subs[1].char_start + 1),
            (0, word_subs[2].char_start + 3)
        ))
    );

    // 4. 英文词内 IME 预编辑回归：插入较长英文 preedit 后触发整词虚拟折行且不污染主缓存。
    let builds_before_ime = state.wrap_layout_build_count();
    state.move_cursor_to(0, 8, false);
    let preedit = "compositing_preview";
    assert!(
        word_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::ImePreedit {
                    text: preedit.to_owned(),
                    cursor: Some(preedit.len()),
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    let ime_out = word_desc.emit_laid_out(
        902,
        rect,
        ControlState {
            focused: true,
            ..ControlState::default()
        },
        &state,
        &mut text_ctx,
    );
    assert_eq!(
        state.wrap_layout_build_count(),
        builds_before_ime,
        "IME preedit must not rebuild main SoftWrapLayout cache"
    );
    let preedit_ul_count = ime_out
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == Token::PREEDIT_UNDERLINE.index() as u32
        })
        .count();
    assert!(
        preedit_ul_count >= 1,
        "expected PREEDIT_UNDERLINE primitives during Word-mode IME preedit"
    );
    assert!(matches!(
        ime_out.text_input_mode,
        TextInputMode::Active {
            cursor_area: Some(_),
            ..
        }
    ));
}

#[test]
fn soft_wrap_strategy_switching_triggers_exact_rebuild_in_main_and_emit_caches() {
    let layout_rect = Rect::new(0.0, 0.0, 200.0, 160.0);
    let doc: Arc<str> = Arc::from(
        "hello world alpha/beta-gamma delta epsilon\nsecond line with multiple words here\nshort",
    );

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 场景 A：匹配宽度的主缓存路径（Grapheme -> 静帧零重建 -> Word 精确重建 1 次 -> 静帧零重建）。
    let grapheme_desc = CodeEditorDesc::new(layout_rect, 3, 0)
        .with_source_epoch(91)
        .with_initial_source(Arc::clone(&doc))
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let word_desc = grapheme_desc.clone().with_wrap_mode(SoftWrapMode::Word);

    let mut state_a = grapheme_desc.initial_state();
    grapheme_desc.sync_state(&mut state_a);
    assert_eq!(state_a.wrap_layout_build_count(), 1);
    for i in 0..3u64 {
        grapheme_desc.sync_state(&mut state_a);
        let _ = grapheme_desc.emit_laid_out(
            910 + i,
            layout_rect,
            ControlState::default(),
            &state_a,
            &mut text_ctx,
        );
    }
    assert_eq!(state_a.wrap_layout_build_count(), 1);

    // 切换至 Word 策略：仅精确重建 1 次，后续静帧零重建。
    word_desc.sync_state(&mut state_a);
    assert_eq!(state_a.wrap_layout_build_count(), 2);
    assert_eq!(
        state_a
            .cached_wrap_layout()
            .map(unbound_widgets::soft_wrap::SoftWrapLayout::strategy),
        Some(SoftWrapStrategy::Word)
    );
    for i in 0..3u64 {
        word_desc.sync_state(&mut state_a);
        let _ = word_desc.emit_laid_out(
            920 + i,
            layout_rect,
            ControlState::default(),
            &state_a,
            &mut text_ctx,
        );
    }
    assert_eq!(state_a.wrap_layout_build_count(), 2);

    // 场景 B：Rect::ZERO 描述符走渲染期内部缓存 WrapRenderCacheInner，切换策略同样精确重建 1 次。
    let zero_grapheme = CodeEditorDesc::new(Rect::ZERO, 3, 0)
        .with_source_epoch(92)
        .with_initial_source(doc)
        .with_wrap_mode(SoftWrapMode::Grapheme);
    let zero_word = zero_grapheme.clone().with_wrap_mode(SoftWrapMode::Word);

    let mut state_b = zero_grapheme.initial_state();
    for i in 0..3u64 {
        zero_grapheme.sync_state(&mut state_b);
        let _ = zero_grapheme.emit_laid_out(
            930 + i,
            layout_rect,
            ControlState::default(),
            &state_b,
            &mut text_ctx,
        );
    }
    assert_eq!(state_b.wrap_layout_build_count(), 1);

    for i in 0..3u64 {
        zero_word.sync_state(&mut state_b);
        let _ = zero_word.emit_laid_out(
            940 + i,
            layout_rect,
            ControlState::default(),
            &state_b,
            &mut text_ctx,
        );
    }
    assert_eq!(
        state_b.wrap_layout_build_count(),
        2,
        "switching strategy on WrapRenderCacheInner must trigger exactly one rebuild"
    );
}

#[test]
fn read_only_prehighlighted_slice_skips_secondary_wrap_and_locks_horizontal_scroll() {
    use unbound_widgets::ergonomics::WidgetInputEvent;

    let rect = Rect::new(0.0, 0.0, 180.0, 160.0);
    let long_line = "hello world alpha beta gamma delta epsilon zeta eta theta iota kappa";
    let spans = vec![vec![CodeHighlightSpan {
        start_col: 0,
        end_col: long_line.chars().count(),
        token: Token::TEXT_PRIMARY,
    }]];

    let desc = CodeEditorDesc::new(rect, 1, 0)
        .with_read_only(true)
        .with_lines(vec![long_line.to_owned()])
        .with_prehighlighted_spans(spans)
        .with_wrap_mode(SoftWrapMode::Word)
        .with_scroll(Vec2::new(64.0, 0.0));

    // 开启软换行模式时一致隐藏水平滚动条并锁定 scroll_x = 0.0。
    assert!(!desc.shows_horizontal_scrollbar());
    let mut state = desc.initial_state();
    assert_eq!(state.scroll_x, 0.0);

    desc.sync_state(&mut state);
    assert_eq!(
        state.scroll_x, 0.0,
        "sync_state on read-only prehighlighted slice must keep scroll_x locked to 0.0 when wrap_mode is enabled"
    );

    // 横向滚轮被忽略且不产生水平滚动。
    let wheel_changed = desc
        .reduce(
            &mut state,
            rect,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(-3.0, 0.0),
            },
            &unbound_widgets::WidgetReduceCtx::default(),
        )
        .is_consumed();
    assert!(!wheel_changed);
    assert_eq!(state.scroll_x, 0.0);

    // 渲染路径不触发二次折行（1 个逻辑长行仍只渲染在 1 条 Y 行带上，且不构建 SoftWrapLayout）。
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);
    let out = desc.emit_laid_out(950, rect, ControlState::default(), &state, &mut text_ctx);
    assert_eq!(
        state.wrap_layout_build_count(),
        0,
        "read-only prehighlighted slice must not build SoftWrapLayout"
    );
    let gutter_w = desc.effective_gutter_width(rect.width(), 1);
    let text_ys: BTreeSet<i32> = out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph && p.local_pos[0] >= rect.origin.x + gutter_w)
        .map(|p| (p.local_pos[1] / 10.0).round() as i32)
        .collect();
    assert_eq!(
        text_ys.len(),
        1,
        "read-only prehighlighted slice must not perform secondary wrapping, got {text_ys:?}"
    );
}
