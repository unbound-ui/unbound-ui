//! Showcase 全面诊断与核心控件修复的回归契约测试。
//!
//! 覆盖：
//! 1. `TagInput` 标签芯片关闭按钮右侧留白对称性（`TAG_CLOSE_RIGHT_INSET`）。
//! 2. `OverlaySurface::append_child_primitives` 的载荷偏移与裁剪节点重定位。
//! 3. `SearchBox` 下拉列表多行富文本载荷索引不重叠、不越界，且列表行受 `list_viewport` 裁剪不覆盖底部栏。
//! 4. `CalendarDatePicker` 展开态通过 `UiWidget::emit_laid_out` 渲染真实日历视图并支持点击归约。

use std::collections::HashSet;

use unbound_gpu::data::{GpuPayload, PrimType, SubElement};
use unbound_gpu::{CLIP_NONE, GpuClipNode};
use unbound_math::Rect;
use unbound_text::{GlyphCache, GlyphQuad, SpanColor, TextEngine};
use unbound_theme::Token;
use unbound_widgets::calendar_date_picker::{CalendarDatePickerDesc, CalendarDatePickerState};
use unbound_widgets::date_picker::NaiveDate;
use unbound_widgets::rich_text_line::ColoredGlyphQuad;
use unbound_widgets::search_box::{
    SearchBoxDesc, SearchBoxMode, SearchBoxState, SearchBoxVisual, SearchItem, emit_search_box,
};
use unbound_widgets::tag_input::{
    TAG_CLOSE, TAG_CLOSE_RIGHT_INSET, TagInputDesc, TagInputState, layout_tags,
};
use unbound_widgets::{
    ControlState, FluentIcon, OverlaySurface, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
};

#[test]
fn tag_input_close_button_preserves_right_inset() {
    let desc = TagInputDesc::new(Rect::new(0.0, 0.0, 420.0, 40.0));
    let mut state = TagInputState::new();
    for tag in ["rust", "vulkan", "wgpu", "fluent"] {
        assert!(state.insert_tag(tag, &desc));
    }

    let layout = layout_tags(&desc, &state, |s| s.chars().count() as f32 * 7.5);
    assert_eq!(layout.chips.len(), 4);
    assert_eq!(layout.close.len(), 4);

    for (chip, close) in layout.chips.iter().zip(layout.close.iter()) {
        assert!(
            close.origin.x >= chip.origin.x,
            "close button left edge must stay inside chip"
        );
        assert!(
            close.max().x <= chip.max().x,
            "close button right edge must stay inside chip"
        );
        let right_margin = chip.max().x - close.max().x;
        assert!(
            (right_margin - TAG_CLOSE_RIGHT_INSET).abs() < 1e-3,
            "close button right inset must equal TAG_CLOSE_RIGHT_INSET ({TAG_CLOSE_RIGHT_INSET}), got {right_margin}"
        );
        assert!(
            (close.width() - TAG_CLOSE).abs() < 1e-3,
            "close button width must equal TAG_CLOSE ({TAG_CLOSE})"
        );
    }
}

#[test]
fn overlay_append_child_primitives_relocates_payload_and_clip_indices() {
    let mut overlay = OverlaySurface::popover(1, Rect::new(0.0, 0.0, 300.0, 200.0));
    overlay.payloads.push(GpuPayload::default());
    overlay.payloads.push(GpuPayload::default());
    overlay
        .clips
        .push(GpuClipNode::from_aabb([0.0, 0.0, 300.0, 200.0]));

    let mut child = WidgetOutput::default();
    let mut glyph_prim = unbound_widgets::primitive::instance(
        Rect::new(10.0, 10.0, 12.0, 12.0),
        [0.0; 4],
        Token::TEXT_PRIMARY,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Glyph,
        SubElement::Content,
        1,
    );
    glyph_prim.extra_payload_idx = 0;
    glyph_prim.clip_idx = 0;
    child.primitives.push(glyph_prim);
    child.payloads.push(GpuPayload::default());
    child
        .clips
        .push(GpuClipNode::from_aabb([4.0, 4.0, 104.0, 24.0]));

    overlay.append_child_primitives(child);

    assert_eq!(overlay.payloads.len(), 3);
    assert_eq!(overlay.clips.len(), 2);
    let appended = overlay.primitives.last().expect("child primitive appended");
    assert_eq!(
        appended.extra_payload_idx, 2,
        "child primitive payload index must be shifted by +2"
    );
    assert_eq!(
        appended.clip_idx, 1,
        "child primitive clip index must be shifted by +1"
    );
}

#[test]
fn search_box_dropdown_relocates_row_glyph_payloads_and_clips_rows() {
    let items = vec![
        SearchItem::new("item-0", "Schema Form").with_leading_icon(FluentIcon::Search),
        SearchItem::new("item-1", "Address Bar").with_leading_icon(FluentIcon::Folder),
        SearchItem::new("item-2", "Calendar Date Picker").with_leading_icon(FluentIcon::Calendar),
    ];
    let desc = SearchBoxDesc::new(Rect::new(20.0, 16.0, 320.0, 32.0))
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(items);
    let mut state = SearchBoxState {
        open: true,
        ..SearchBoxState::default()
    };

    let make_row_glyphs = |row_idx: usize| -> Vec<ColoredGlyphQuad> {
        (0..3)
            .map(|c| ColoredGlyphQuad {
                quad: GlyphQuad {
                    rect: Rect::new(
                        40.0 + c as f32 * 8.0,
                        60.0 + row_idx as f32 * 32.0,
                        7.0,
                        14.0,
                    ),
                    uv: [0.0, 0.0, 0.1, 0.1],
                    layer: 0,
                    color: false,
                    msdf: false,
                    phase: 0,
                },
                color: SpanColor::Token(Token::TEXT_PRIMARY),
                opacity: 1.0,
            })
            .collect()
    };
    let row_colored_glyphs = vec![make_row_glyphs(0), make_row_glyphs(1), make_row_glyphs(2)];
    let row_decorations = vec![Vec::new(), Vec::new(), Vec::new()];

    let visual = SearchBoxVisual {
        row_colored_glyphs: &row_colored_glyphs,
        row_decorations: &row_decorations,
        ..SearchBoxVisual::default()
    };

    let output = emit_search_box(
        100,
        &desc,
        &mut state,
        ControlState::default(),
        Rect::new(0.0, 0.0, 1280.0, 720.0),
        &visual,
    );

    assert_eq!(
        output.overlays.len(),
        1,
        "open search box must emit 1 dropdown overlay"
    );
    let overlay = &output.overlays[0];
    assert!(
        !overlay.clips.is_empty(),
        "dropdown overlay must include a dedicated list viewport clip node"
    );

    let mut seen_glyph_payloads = HashSet::new();
    let mut glyph_count = 0usize;
    for prim in &overlay.primitives {
        if prim.prim_type() == PrimType::Glyph {
            glyph_count += 1;
            assert!(
                (prim.extra_payload_idx as usize) < overlay.payloads.len(),
                "glyph payload index {} out of bounds (len={})",
                prim.extra_payload_idx,
                overlay.payloads.len()
            );
            assert!(
                seen_glyph_payloads.insert(prim.extra_payload_idx),
                "glyph payload index {} collided across rows",
                prim.extra_payload_idx
            );
            assert_ne!(
                prim.clip_idx, CLIP_NONE,
                "list row glyph primitive must bind list viewport clip node"
            );
        }
    }
    assert_eq!(
        glyph_count, 9,
        "expected 9 unique glyph payloads across 3 rows"
    );
}

#[test]
fn calendar_date_picker_open_flyout_renders_calendar_and_reduces_clicks() {
    let trigger = Rect::new(40.0, 40.0, 240.0, 32.0);
    let desc = CalendarDatePickerDesc::new(trigger);
    let today = NaiveDate::new(2026, 11, 24).expect("valid date");
    let closed_state = CalendarDatePickerState::with_date(today);
    let mut open_state = CalendarDatePickerState::with_date(today);
    open_state.open = true;

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    let closed_out = desc.emit_laid_out(
        1,
        trigger,
        ControlState::default(),
        &closed_state,
        &mut text_ctx,
    );
    let open_out = desc.emit_laid_out(
        1,
        trigger,
        ControlState::default(),
        &open_state,
        &mut text_ctx,
    );

    assert!(
        closed_out.overlays.is_empty(),
        "closed CalendarDatePicker must not emit calendar overlay"
    );
    assert_eq!(
        open_out.overlays.len(),
        1,
        "open CalendarDatePicker must emit 1 calendar popover overlay"
    );
    assert!(
        open_out.overlays[0].primitives.len() > 20,
        "open CalendarDatePicker overlay must render full calendar primitives (got {})",
        open_out.overlays[0].primitives.len()
    );

    let mut interactive = CalendarDatePickerState::with_date(today);
    assert!(!interactive.open);
    let toggled = desc
        .reduce(
            &mut interactive,
            trigger,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: trigger.center(),
                click_count: 1,
                shift: false,
            },
            &unbound_widgets::WidgetReduceCtx::default(),
        )
        .is_consumed();
    assert!(toggled);
    assert!(
        interactive.open,
        "clicking trigger must open calendar flyout"
    );
}
