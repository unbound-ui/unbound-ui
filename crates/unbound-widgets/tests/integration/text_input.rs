//! 通过真实命中测试器的端到端文本输入行为测试。
//!
//! `text_input.rs` 中的单元测试独立覆盖归约器。
//! 本测试将输出的命中区域与语义节点安装到 `TestApp` 中，
//! 从而沿用与窗口外壳相同的路径验证点击、文本光标与无障碍值。
//!

use unbound_gpu::data::{CLIP_NONE, PrimType};
use unbound_headless::driver::TestApp;
use unbound_input::{CursorKind, KeyChord};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, GlyphQuad, TextEngine};
use unbound_widgets::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx};
use unbound_widgets::path_picker::PathPickerDesc;
use unbound_widgets::search_box::SearchBoxDesc;
use unbound_widgets::text_input::{
    TEXT_INPUT_CLIP_IDX, TextEditState, TextInputDesc, TextInputEvent, TextInputVisual,
    TextInputWidget, ValidationState, emit_text_input, reduce_text_input,
};
use unbound_widgets::{ControlState, WidgetHarness};

const FIELD: u64 = 42;

fn desc() -> TextInputDesc {
    TextInputDesc::new(Rect::new(20.0, 20.0, 260.0, 36.0))
        .with_accessible_name("Search")
        .with_placeholder("type to search")
}

fn widget(edit: TextEditState) -> TextInputWidget {
    TextInputWidget {
        node: FIELD,
        desc: desc(),
        edit,
        visual: TextInputVisual {
            caret: Rect::new(30.0, 24.0, 1.5, 20.0),
            selection: None,
            ..TextInputVisual::default()
        },
    }
}

#[test]
fn the_field_is_pickable_and_requests_the_text_cursor() {
    let mut harness = WidgetHarness::new(widget(TextEditState::new()), Vec::new());
    harness.hover();

    assert_eq!(harness.app.cursor(), CursorKind::Text);
    let report = harness.click();
    assert_eq!(report.clicked(), Some(FIELD));
}

#[test]
fn clicking_does_not_panic_when_the_point_is_outside_the_field() {
    let mut app = TestApp::new((800.0, 600.0));
    let output = emit_text_input(
        FIELD,
        &desc(),
        ControlState::default(),
        &TextEditState::new(),
        &TextInputVisual::default(),
        &mut [],
    );
    let mut semantics = unbound_a11y::Semantics::new(1);
    semantics.upsert(FIELD, output.a11y.clone().unwrap());
    app.install(output.hit.clone().into_iter().collect(), semantics);

    assert_eq!(app.click(Vec2::new(700.0, 500.0)).clicked(), None);
}

#[test]
fn typing_updates_the_accessible_value() {
    let mut edit = TextEditState::new();
    let mut harness = WidgetHarness::new(widget(TextEditState::new()), Vec::new());
    harness.focus();

    let outcome = reduce_text_input(&desc(), &mut edit, &TextInputEvent::Insert("你好".into())); // lang-ok: CJK insert sample
    assert!(outcome.changed);
    harness.desc.edit = edit;
    harness.rebuild();

    assert_eq!(
        harness.output.a11y.as_ref().map(|node| node.value.as_str()),
        Some("你好") // lang-ok: CJK value round-trip
    );
}

#[test]
fn the_ime_preedit_is_replaced_by_the_commit_without_duplicating_text() {
    let mut edit = TextEditState::with_text("ab");
    reduce_text_input(
        &desc(),
        &mut edit,
        &TextInputEvent::ImePreedit {
            text: "ni".into(),
            cursor: None,
        },
    );
    reduce_text_input(
        &desc(),
        &mut edit,
        &TextInputEvent::ImeCommit { text: "你".into() }, // lang-ok: CJK IME commit sample
    );
    assert_eq!(edit.text(), "ab你"); // lang-ok: CJK IME result
    assert_eq!(edit.preedit(), None);
    assert_eq!(edit.cursor(), 5);
}

fn reduce(edit: &mut TextEditState, event: TextInputEvent) {
    reduce_text_input(&desc(), edit, &event);
}

#[test]
fn ensure_caret_visible_scrolls_just_enough() {
    let mut edit = TextEditState::with_text("0123456789");
    edit.ensure_caret_visible(300.0, 100.0);
    assert_eq!(edit.scroll_x(), 200.0);
    edit.ensure_caret_visible(250.0, 100.0);
    assert_eq!(
        edit.scroll_x(),
        200.0,
        "a caret inside the window does not scroll"
    );
    edit.ensure_caret_visible(120.0, 100.0);
    assert_eq!(
        edit.scroll_x(),
        120.0,
        "a caret before the window pulls it left"
    );
    edit.ensure_caret_visible(-10.0, 100.0);
    assert_eq!(edit.scroll_x(), 0.0);
}

#[test]
fn word_movement_skips_separators_and_extend_selects_a_word() {
    let mut edit = TextEditState::with_text("hello world foo");
    reduce(&mut edit, TextInputEvent::MoveWordLeft { extend: false });
    assert_eq!(edit.cursor(), 12);
    reduce(&mut edit, TextInputEvent::MoveWordLeft { extend: false });
    assert_eq!(edit.cursor(), 6);

    reduce(&mut edit, TextInputEvent::MoveWordRight { extend: false });
    assert_eq!(edit.cursor(), 11);

    let mut edit = TextEditState::with_text("hello world");
    reduce(&mut edit, TextInputEvent::Home { extend: false });
    reduce(&mut edit, TextInputEvent::MoveWordRight { extend: true });
    assert_eq!(edit.selected_text(), Some("hello"));
}

#[test]
fn deleting_a_word_removes_it_without_touching_the_rest() {
    let mut edit = TextEditState::with_text("hello world");
    reduce(&mut edit, TextInputEvent::DeleteWordBack);
    assert_eq!(edit.text(), "hello ");
    assert_eq!(edit.cursor(), 6);

    let mut edit = TextEditState::with_text("hello world");
    edit.set_cursor(0, false);
    reduce(&mut edit, TextInputEvent::DeleteWordForward);
    assert_eq!(edit.text(), " world");
    assert_eq!(edit.cursor(), 0);
}

#[test]
fn triple_click_selects_the_whole_buffer() {
    let mut edit = TextEditState::with_text("abc def");
    reduce(&mut edit, TextInputEvent::TripleClick);
    assert_eq!(edit.selected_text(), Some("abc def"));
}

#[test]
fn a_password_field_masks_its_text_and_refuses_copy_and_cut() {
    let desc = desc().password(true);
    assert_eq!(desc.display_text("你好abc"), "•••••"); // lang-ok: CJK masking sample

    let mut edit = TextEditState::with_text("secret");
    reduce_text_input(&desc, &mut edit, &TextInputEvent::SelectAll);
    let copy = reduce_text_input(&desc, &mut edit, &TextInputEvent::Copy);
    assert_eq!(copy.copied, None);
    let cut = reduce_text_input(&desc, &mut edit, &TextInputEvent::Cut);
    assert_eq!(cut.cut, None);
    assert_eq!(edit.text(), "secret");
}

#[test]
fn validation_drives_the_border_token() {
    let edit = TextEditState::with_text("abc");
    let visual = TextInputVisual::default();
    let error = desc().with_validation(ValidationState::Error);
    let output = emit_text_input(1, &error, ControlState::default(), &edit, &visual, &mut []);
    assert_eq!(
        output.primitives[0].border_token_or_tex,
        unbound_theme::Token::INPUT_BORDER_ERROR.raw() as u32
    );

    let warning = desc().with_validation(ValidationState::Warning);
    let output = emit_text_input(
        1,
        &warning,
        ControlState::default(),
        &edit,
        &visual,
        &mut [],
    );
    assert_eq!(
        output.primitives[0].border_token_or_tex,
        unbound_theme::Token::INPUT_BORDER_WARNING.raw() as u32
    );

    let focused = ControlState {
        focused: true,
        ..ControlState::default()
    };
    let output = emit_text_input(1, &desc(), focused, &edit, &visual, &mut []);
    // 聚焦不改变整圈描边（`TextControlBorderThemeThickness = 1`），
    // 只把底边强调条点亮为 2px PRIMARY。
    assert_eq!(
        output.primitives[0].border_token_or_tex,
        unbound_theme::Token::CONTROL_STROKE.raw() as u32
    );
    assert_eq!(
        output.primitives[1].fill_token_or_uv,
        unbound_theme::Token::PRIMARY.raw() as u32
    );
    assert!((output.primitives[1].opacity() - 1.0).abs() < 0.01);
}

#[test]
fn an_ime_preedit_paints_the_underline_only_while_composing() {
    let mut edit = TextEditState::with_text("ab");
    reduce(
        &mut edit,
        TextInputEvent::ImePreedit {
            text: "ni".into(),
            cursor: None,
        },
    );
    let visual = TextInputVisual {
        preedit: Some(Rect::new(38.0, 40.0, 20.0, 2.0)),
        ..TextInputVisual::default()
    };
    let composing = emit_text_input(1, &desc(), ControlState::default(), &edit, &visual, &mut []);
    assert_eq!(
        composing.primitives[4].fill_token_or_uv,
        unbound_theme::Token::PREEDIT_UNDERLINE.raw() as u32
    );
    assert!((composing.primitives[4].opacity() - 1.0).abs() < 0.01);

    let idle = TextInputVisual {
        preedit: Some(Rect::new(38.0, 40.0, 20.0, 2.0)),
        ..TextInputVisual::default()
    };
    let output = emit_text_input(
        1,
        &desc(),
        ControlState::default(),
        &TextEditState::with_text("ab"),
        &idle,
        &mut [],
    );
    assert_eq!(output.primitives[4].opacity(), 0.0);
}

#[test]
fn the_caret_respects_its_blink_phase() {
    let edit = TextEditState::with_text("abc");
    let focused = ControlState {
        focused: true,
        ..ControlState::default()
    };
    let hidden = TextInputVisual {
        caret_visible: false,
        ..TextInputVisual::default()
    };
    let output = emit_text_input(1, &desc(), focused, &edit, &hidden, &mut []);
    assert_eq!(output.primitives[3].opacity(), 0.0);

    let shown = emit_text_input(
        1,
        &desc(),
        focused,
        &edit,
        &TextInputVisual::default(),
        &mut [],
    );
    assert!((shown.primitives[3].opacity() - 1.0).abs() < 0.01);
}

#[test]
fn the_clear_affordance_sits_inside_the_trailing_padding() {
    let desc = desc().clearable(true);
    let clear = desc.clear_rect();
    // WinUI 内嵌按钮外边距 `TextBoxInnerButtonMargin = 0,4,4,4`，右缘距栏边 4px。
    assert!((clear.max().x - (desc.rect.max().x - 4.0)).abs() < 0.01);
    assert!(clear.max().y <= desc.rect.max().y);
    assert!(clear.origin.x >= desc.rect.origin.x);
}

fn make_text_ctx<'a>(engine: &'a mut TextEngine, cache: &'a mut GlyphCache) -> TextCtx<'a> {
    TextCtx {
        engine,
        cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    }
}

#[test]
fn emit_text_input_binds_text_clip_to_glyphs_selection_caret_and_preedit() {
    let input_desc = desc();
    let mut edit = TextEditState::with_text("C:\\Users\\dev\\very-long-workspace-path\\project");
    reduce_text_input(
        &input_desc,
        &mut edit,
        &TextInputEvent::ImePreedit {
            text: "abc".into(),
            cursor: None,
        },
    );
    let visual = TextInputVisual {
        caret: Rect::new(44.0, 26.0, 1.5, 20.0),
        selection: Some(Rect::new(32.0, 26.0, 48.0, 20.0)),
        preedit: Some(Rect::new(40.0, 44.0, 24.0, 2.0)),
        caret_visible: true,
    };
    let mut glyphs = vec![GlyphQuad {
        rect: Rect::new(32.0, 28.0, 320.0, 16.0),
        uv: [0.0, 0.0, 1.0, 1.0],
        layer: 0,
        color: false,
        msdf: false,
        phase: 0,
    }];
    let focused = ControlState {
        focused: true,
        ..ControlState::default()
    };
    let output = emit_text_input(FIELD, &input_desc, focused, &edit, &visual, &mut glyphs);

    assert_eq!(output.clips.len(), 2);
    assert_eq!(
        output.clips[TEXT_INPUT_CLIP_IDX as usize].aabb_clip,
        input_desc.text_content_rect().to_min_max_array()
    );
    // 选区（2）、光标（3）、预编辑下划线（4）与全部字形图元均须绑定局部文本裁剪节点。
    assert_eq!(output.primitives[2].clip_idx, TEXT_INPUT_CLIP_IDX);
    assert_eq!(output.primitives[3].clip_idx, TEXT_INPUT_CLIP_IDX);
    assert_eq!(output.primitives[4].clip_idx, TEXT_INPUT_CLIP_IDX);
    let glyph_prims: Vec<_> = output
        .primitives
        .iter()
        .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
        .collect();
    assert!(!glyph_prims.is_empty());
    assert!(
        glyph_prims
            .iter()
            .all(|p| p.clip_idx == TEXT_INPUT_CLIP_IDX && p.clip_idx != CLIP_NONE)
    );
}

#[test]
fn copyable_text_input_clips_text_before_copy_button() {
    let copyable_desc = desc().copyable(true);
    let edit = TextEditState::with_text("C:\\Users\\dev\\very-long-workspace-path\\archive");
    let output = emit_text_input(
        FIELD,
        &copyable_desc,
        ControlState::default(),
        &edit,
        &TextInputVisual::default(),
        &mut [],
    );

    let text_clip = output.clips[TEXT_INPUT_CLIP_IDX as usize].aabb_clip;
    let copy_rect = copyable_desc.copy_rect();
    assert!(
        text_clip[2] <= copy_rect.origin.x,
        "text clip right edge ({}) must not overlap copy button origin.x ({})",
        text_clip[2],
        copy_rect.origin.x
    );
    assert!(
        text_clip[2] < desc().text_content_rect().max().x,
        "copyable text clip right edge must shrink compared to non-copyable input"
    );
}

#[test]
fn declarative_text_input_scrolls_with_caret_hits_scrolled_offset_and_resets_on_blur() {
    let rect = Rect::new(20.0, 20.0, 180.0, 32.0);
    let long_path = "C:\\Users\\dev\\unbound-ui\\crates\\unbound-widgets\\src\\text_input.rs";
    let input_desc = TextInputDesc::new(rect).with_placeholder("Enter path");
    let mut state = input_desc.initial_state();
    let reduce_ctx = WidgetReduceCtx::new(FIELD);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    // 粘贴超长路径并聚焦发射：scroll_x 必须大于 0 且光标与所有字形绑定局部文本裁剪。
    let paste_out = input_desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::Paste(long_path.to_owned()),
        &reduce_ctx,
    );
    assert!(paste_out.consumed);
    let focused = ControlState {
        focused: true,
        ..ControlState::default()
    };
    let focused_out = input_desc.emit_laid_out(FIELD, rect, focused, &state, &mut text_ctx);
    let scrolled_x = state.scroll_x();
    assert!(
        scrolled_x > 0.0,
        "long path at end caret must scroll horizontally when focused, got {scrolled_x}"
    );
    let text_r = input_desc.text_content_rect();
    let caret = focused_out.primitives[3];
    assert!(
        caret.local_pos[0] >= text_r.origin.x - 0.5
            && caret.local_pos[0] + caret.size[0] <= text_r.max().x + 0.5,
        "focused caret {:?}..{} must stay within visible text rect {:?}",
        caret.local_pos[0],
        caret.local_pos[0] + caret.size[0],
        text_r
    );
    assert!(
        focused_out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .all(|p| p.clip_idx == TEXT_INPUT_CLIP_IDX && p.clip_idx != CLIP_NONE)
    );

    // 聚焦滚动状态下点击可见文本区左侧附近，指针命中必须计入 scroll_x，光标不会落回开头 0。
    let click_pos = Vec2::new(text_r.origin.x + 12.0, rect.origin.y + rect.height() * 0.5);
    let click_scrolled = input_desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::PointerDown {
            button: unbound_input::PointerButton::Left,
            pos: click_pos,
            click_count: 1,
            shift: false,
        },
        &reduce_ctx,
    );
    assert!(click_scrolled.consumed);
    let scrolled_hit_cursor = state.cursor();
    assert!(
        scrolled_hit_cursor > 8,
        "pointer hit while scrolled ({scrolled_x}) must include scroll_x, got {scrolled_hit_cursor}"
    );

    // 按 Home 回到开头后，聚焦发射应将 scroll_x 拉回 0；再按 End 应重新滚向末尾。
    let _ = input_desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::KeyDown(KeyChord::named("Home")),
        &reduce_ctx,
    );
    let _ = input_desc.emit_laid_out(FIELD, rect, focused, &state, &mut text_ctx);
    assert_eq!(state.scroll_x(), 0.0);

    let _ = input_desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::KeyDown(KeyChord::named("End")),
        &reduce_ctx,
    );
    let _ = input_desc.emit_laid_out(FIELD, rect, focused, &state, &mut text_ctx);
    assert!(state.scroll_x() > 0.0);

    // 失焦后 emit_laid_out 必须将 scroll_x 归零左对齐展示开头。
    let blurred = ControlState::default();
    let blurred_out = input_desc.emit_laid_out(FIELD, rect, blurred, &state, &mut text_ctx);
    assert_eq!(state.scroll_x(), 0.0);
    let first_glyph = blurred_out
        .primitives
        .iter()
        .find(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
        .expect("blurred text input should emit glyphs");
    assert!(
        (first_glyph.local_pos[0] - text_r.origin.x).abs() <= 4.0,
        "blurred first glyph x ({}) should align near text_r.origin.x ({})",
        first_glyph.local_pos[0],
        text_r.origin.x
    );

    // 失焦归零后点击同一左侧坐标，命中位置应回到开头附近（远小于滚动态命中偏移）。
    let _ = input_desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::PointerDown {
            button: unbound_input::PointerButton::Left,
            pos: click_pos,
            click_count: 1,
            shift: false,
        },
        &reduce_ctx,
    );
    assert!(
        state.cursor() < scrolled_hit_cursor,
        "pointer hit after blur reset ({}) should be earlier than scrolled hit ({})",
        state.cursor(),
        scrolled_hit_cursor
    );
}

#[test]
fn declarative_search_box_clips_between_icon_and_clear_and_syncs_scroll_x() {
    let rect = Rect::new(16.0, 16.0, 200.0, 32.0);
    let search_desc = SearchBoxDesc::new(rect).with_placeholder("Search files...");
    let mut state = search_desc.initial_state();
    let reduce_ctx = WidgetReduceCtx::new(FIELD);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    let long_query = "very_long_search_query_for_settings_and_asset_paths_overflow_verification";
    let _ = search_desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::Paste(long_query.to_owned()),
        &reduce_ctx,
    );
    let focused = ControlState {
        focused: true,
        ..ControlState::default()
    };
    let focused_out = search_desc.emit_laid_out(FIELD, rect, focused, &state, &mut text_ctx);
    assert!(state.edit.scroll_x() > 0.0);

    // 搜索框文本裁剪区左边界须避开左侧放大镜槽（+28px），右边界须避开右侧清空按钮。
    let text_clip = focused_out.clips[TEXT_INPUT_CLIP_IDX as usize].aabb_clip;
    let clear_rect = search_desc.clear_button_rect();
    assert!(text_clip[0] >= rect.origin.x + 28.0 - 0.01);
    assert!(text_clip[2] <= clear_rect.origin.x);
    assert!(
        focused_out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .all(|p| p.clip_idx != CLIP_NONE)
    );

    // 滚动态点击搜索文本区左侧须计入 scroll_x。
    let click_pos = Vec2::new(text_clip[0] + 10.0, rect.origin.y + rect.height() * 0.5);
    let _ = search_desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::PointerDown {
            button: unbound_input::PointerButton::Left,
            pos: click_pos,
            click_count: 1,
            shift: false,
        },
        &reduce_ctx,
    );
    assert!(
        state.edit.cursor() > 6,
        "search box pointer hit while scrolled must account for scroll_x, got {}",
        state.edit.cursor()
    );

    // 失焦后归零 scroll_x。
    let _ = search_desc.emit_laid_out(FIELD, rect, ControlState::default(), &state, &mut text_ctx);
    assert_eq!(state.edit.scroll_x(), 0.0);
}

#[test]
fn path_picker_input_clips_long_path_and_syncs_horizontal_scroll() {
    let long_path = "D:\\MediaLibrary\\Projects\\2026\\AssetMigration\\VeryLongSubDir";
    let picker = PathPickerDesc::directory(long_path);
    let input_desc = picker.text_input_desc(long_path);
    let rect = Rect::new(10.0, 10.0, 180.0, 32.0);
    let state = input_desc.initial_state();
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = make_text_ctx(&mut engine, &mut cache);

    let focused = ControlState {
        focused: true,
        ..ControlState::default()
    };
    let focused_out = input_desc.emit_laid_out(FIELD, rect, focused, &state, &mut text_ctx);
    assert!(state.scroll_x() > 0.0);
    assert!(
        focused_out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .all(|p| p.clip_idx == TEXT_INPUT_CLIP_IDX && p.clip_idx != CLIP_NONE)
    );

    let _ = input_desc.emit_laid_out(FIELD, rect, ControlState::default(), &state, &mut text_ctx);
    assert_eq!(state.scroll_x(), 0.0);
}
