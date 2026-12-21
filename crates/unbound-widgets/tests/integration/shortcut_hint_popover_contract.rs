//! `ShortcutHintPopover` 通用快捷键提示悬停弹窗与 `InputDropdownFooter` 收敛契约集成测试。

use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_widgets::input_dropdown::{
    InputDropdownDesc, InputDropdownFooter, InputDropdownItem, InputDropdownShortcutItem,
    InputDropdownState, emit_input_dropdown_with_shaper,
};
use unbound_widgets::overlay::TOOLTIP_VIEWPORT_MARGIN;
use unbound_widgets::shortcut_hint_popover::{
    SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT, SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT,
    SHORTCUT_HINT_POPOVER_MAX_WIDTH, SHORTCUT_HINT_POPOVER_MIN_WIDTH,
    SHORTCUT_HINT_POPOVER_ROW_GAP, ShortcutHintItem, ShortcutHintPopoverDesc,
    ShortcutHintPopoverState, compute_shortcut_hint_popover_layout,
    compute_shortcut_hint_popover_layout_with_shaper, emit_shortcut_hint_popover_with_shaper,
    emit_shortcut_hint_popover_with_text_ctx,
};

fn mock_cjk_aware_shaper(text: &str, origin: Vec2, font_size: f32) -> Vec<GlyphQuad> {
    let mut x = origin.x;
    let line_h = (font_size * 1.4).round();
    let glyph_h = (font_size * 0.9).max(1.0);
    let top = origin.y + (line_h - glyph_h) * 0.8;
    let mut quads = Vec::new();
    for ch in text.chars() {
        let is_wide = matches!(
            ch as u32,
            0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF01..=0xFF60
        );
        let adv = if is_wide { font_size } else { font_size * 0.58 };
        quads.push(GlyphQuad {
            rect: Rect::new(x, top, adv, glyph_h),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        });
        x += adv;
    }
    quads
}

#[test]
fn shortcut_hint_popover_wraps_long_cjk_description_and_grows_height() {
    let trigger = Rect::new(360.0, 380.0, 28.0, 28.0);
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let title = "子目录筛选快捷键"; // lang-ok: CJK description wrap contract fixture
    let filter_label = "即时筛选"; // lang-ok: CJK description wrap contract fixture
    let any_char = "任意字符"; // lang-ok: CJK wide keycap contract fixture
    let open_label = "打开目录"; // lang-ok: CJK description wrap contract fixture
    let long_desc = "输入任意中英文字符或拼音首字母即可即时过滤当前目录下的全部子文件夹，使用方向键快速移动焦点，按回车直接进入目标路径。"; // lang-ok: CJK long description wrap contract fixture
    let without_desc = ShortcutHintPopoverDesc::new(trigger, viewport)
        .with_title(title)
        .with_items(vec![
            ShortcutHintItem::new(filter_label, any_char),
            ShortcutHintItem::new(open_label, "Enter"),
        ]);
    let with_long_desc = without_desc.clone().with_description(long_desc);

    let base_layout = compute_shortcut_hint_popover_layout(&without_desc, None);
    let long_layout = compute_shortcut_hint_popover_layout(&with_long_desc, None);

    assert!(long_layout.description_lines.len() >= 2);
    assert!(long_layout.description_rect.is_some());
    assert!(long_layout.divider_rect.is_some());
    assert!(
        long_layout.popover_rect.height()
            > base_layout.popover_rect.height()
                + SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT
                + SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT
    );
    assert!(viewport.contains_rect(&long_layout.popover_rect));
}

#[test]
fn shortcut_hint_popover_prevents_overlap_between_wide_keycap_and_long_label() {
    let trigger = Rect::new(420.0, 420.0, 28.0, 28.0);
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let title = "子目录筛选快捷键"; // lang-ok: CJK wide keycap contract fixture
    let filter_label = "直接输入以即时筛选当前目录"; // lang-ok: CJK wide keycap contract fixture
    let any_char = "任意字符"; // lang-ok: CJK wide keycap contract fixture
    let clear_label = "清空全部筛选条件并关闭下拉菜单"; // lang-ok: CJK wide keycap contract fixture
    let desc = ShortcutHintPopoverDesc::new(trigger, viewport)
        .with_title(title)
        .with_items(vec![
            ShortcutHintItem::new(filter_label, any_char),
            ShortcutHintItem::new(clear_label, "Ctrl+Shift+Backspace"),
        ]);

    let layout =
        compute_shortcut_hint_popover_layout_with_shaper(&desc, &mut mock_cjk_aware_shaper);
    assert!(layout.popover_rect.width() >= SHORTCUT_HINT_POPOVER_MIN_WIDTH);
    assert!(layout.popover_rect.width() <= SHORTCUT_HINT_POPOVER_MAX_WIDTH);
    for row in &layout.rows {
        assert!(
            row.label_rect.max().x + SHORTCUT_HINT_POPOVER_ROW_GAP <= row.hint_rect.origin.x + 0.5,
            "label {:?} overlapped hint {:?}",
            row.label_rect,
            row.hint_rect
        );
        assert!(row.hint_rect.max().x <= layout.popover_rect.max().x + 0.5);
    }
}

#[test]
fn shortcut_hint_popover_clamps_within_narrow_viewport() {
    let trigger = Rect::new(200.0, 220.0, 28.0, 28.0);
    let narrow_viewport = Rect::new(0.0, 0.0, 240.0, 280.0);
    let title = "快捷键说明"; // lang-ok: CJK narrow viewport contract fixture
    let description = "窄视口下说明文案自动折行并且弹窗外框严格钳制在视口安全边距之内。"; // lang-ok: CJK narrow viewport wrap contract fixture
    let filter_label = "即时筛选子目录"; // lang-ok: CJK narrow viewport contract fixture
    let any_char = "任意字符"; // lang-ok: CJK wide keycap contract fixture
    let open_label = "确认打开"; // lang-ok: CJK narrow viewport contract fixture
    let desc = ShortcutHintPopoverDesc::new(trigger, narrow_viewport)
        .with_title(title)
        .with_description(description)
        .with_items(vec![
            ShortcutHintItem::new(filter_label, any_char),
            ShortcutHintItem::new(open_label, "Enter"),
        ]);

    let layout = compute_shortcut_hint_popover_layout(&desc, None);
    assert!(
        layout.popover_rect.width()
            <= narrow_viewport.width() - TOOLTIP_VIEWPORT_MARGIN * 2.0 + 0.5
    );
    assert!(narrow_viewport.contains_rect(&layout.popover_rect));
}

#[test]
fn shortcut_hint_popover_supports_standalone_and_nested_overlay_modes() {
    let trigger = Rect::new(320.0, 320.0, 28.0, 28.0);
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let filter_label = "即时筛选"; // lang-ok: CJK overlay mode contract fixture
    let any_char = "任意字符"; // lang-ok: CJK wide keycap contract fixture
    let confirm_label = "确认"; // lang-ok: CJK overlay mode contract fixture
    let title = "快捷键"; // lang-ok: CJK overlay mode contract fixture
    let description = "悬停查看可用快捷键"; // lang-ok: CJK overlay mode contract fixture
    let items = vec![
        ShortcutHintItem::new(filter_label, any_char),
        ShortcutHintItem::new(confirm_label, "Enter"),
    ];

    // 1. 独立一级浮层（OverlaySurface::popover -> nested_level == 0）
    let standalone_desc = ShortcutHintPopoverDesc::new(trigger, viewport)
        .with_title(title)
        .with_description(description)
        .with_items(items.clone())
        .with_nested(false);
    let mut standalone_state = ShortcutHintPopoverState::new();
    standalone_state.open = true;
    let standalone_out = emit_shortcut_hint_popover_with_text_ctx(
        701,
        &standalone_desc,
        &mut standalone_state,
        None,
    );
    assert_eq!(standalone_out.overlays.len(), 1);
    assert_eq!(standalone_out.overlays[0].nested_level, 0);
    assert!(standalone_out.overlays[0].surface_chrome.is_some());

    // 2. 嵌套二级浮层（OverlaySurface::nested_popover -> nested_level == 1）
    let nested_desc = standalone_desc.with_nested(true);
    let mut nested_state = ShortcutHintPopoverState::new();
    nested_state.open = true;
    let nested_out = emit_shortcut_hint_popover_with_shaper(
        702,
        &nested_desc,
        &mut nested_state,
        mock_cjk_aware_shaper,
    );
    assert_eq!(nested_out.overlays.len(), 1);
    assert_eq!(nested_out.overlays[0].nested_level, 1);
    assert!(nested_out.overlays[0].surface_chrome.is_some());
    assert!(
        nested_out.overlays[0]
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())),
        "description + items popover must emit a Token::DIVIDER separator"
    );
}

#[test]
fn input_dropdown_footer_hides_caption_when_shortcuts_present_and_moves_it_to_popover() {
    use unbound_gpu::data::PrimType;
    use unbound_widgets::input_dropdown::compute_input_dropdown_layout;

    let anchor = Rect::new(40.0, 40.0, 320.0, 32.0);
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let caption_text = "直接输入即可筛选当前目录"; // lang-ok: CJK footer caption convergence fixture
    let popover_title = "子目录筛选快捷键"; // lang-ok: CJK footer popover title fixture
    let filter_label = "即时筛选"; // lang-ok: CJK footer shortcut label fixture
    let any_char = "任意字符"; // lang-ok: CJK wide keycap footer fixture

    let desc = InputDropdownDesc::new(anchor, viewport)
        .with_items(vec![InputDropdownItem::new("0", "Documents")])
        .with_footer(
            InputDropdownFooter::new()
                .with_caption(caption_text)
                .with_shortcut_popover_title(popover_title)
                .with_shortcuts(vec![InputDropdownShortcutItem::new(filter_label, any_char)]),
        );
    let layout = compute_input_dropdown_layout(&desc);
    let footer_rect = layout.footer_rect.expect("active footer rect");
    assert!(layout.footer_caption_rect.is_none());

    let mut state = InputDropdownState {
        open: true,
        ..InputDropdownState::new()
    };

    // 关闭悬停弹窗时：页脚底栏仅渲染右侧键盘图标，零字形图元落入页脚区域。
    let out_closed = emit_input_dropdown_with_shaper(800, &desc, &mut state, mock_cjk_aware_shaper);
    assert_eq!(out_closed.overlays.len(), 1);
    assert!(!state.footer_keyboard_rect.is_empty());
    assert_eq!(out_closed.overlays[0].icons.len(), 1);
    let footer_glyph_count = out_closed.overlays[0]
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph && p.local_pos[1] >= footer_rect.origin.y)
        .count();
    assert_eq!(
        footer_glyph_count, 0,
        "footer must not emit caption glyph primitives when shortcuts are present"
    );

    // 悬停键盘图标展开弹窗后：caption 自动收敛展示在悬停弹窗说明区中并附带分隔线。
    assert!(state.update_pointer(state.footer_keyboard_rect.center(), 1000));
    assert!(state.shortcut_popover.open);
    let out_open = emit_input_dropdown_with_shaper(800, &desc, &mut state, mock_cjk_aware_shaper);
    assert_eq!(out_open.overlays.len(), 2);
    assert_eq!(out_open.overlays[1].nested_level, 1);
    assert!(
        out_open.overlays[1]
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())),
        "popover with converged caption description must emit a Token::DIVIDER separator"
    );
    let popover_desc_glyphs = out_open.overlays[1]
        .primitives
        .iter()
        .filter(|p| {
            p.prim_type() == PrimType::Glyph
                && p.fill_token_or_uv == u32::from(Token::TEXT_SECONDARY.raw())
        })
        .count();
    assert!(
        popover_desc_glyphs >= caption_text.chars().count(),
        "popover description should emit glyphs for converged caption text"
    );
}

#[test]
fn embedded_widget_output_text_ctx_emitter_preserves_constant_slot_and_nested_overlay() {
    use unbound_widgets::{
        WidgetOutput, emit_shortcut_hint_popover_into_output_with_text_ctx,
    };

    let trigger_rect = Rect::new(210.0, 220.0, 28.0, 28.0);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let desc = ShortcutHintPopoverDesc::new(trigger_rect, viewport)
        .with_nested(true)
        .with_title("Panel Stack Shortcuts")
        .with_description("Use keyboard or modifier clicks on panel headers.")
        .with_items(vec![
            ShortcutHintItem::new("Solo / Invert", "Alt+Left Click"),
            ShortcutHintItem::new("Expand / Collapse", "Enter / Space"),
        ]);

    let mut state = ShortcutHintPopoverState::new();
    let mut out_idle = WidgetOutput::default();
    emit_shortcut_hint_popover_into_output_with_text_ctx(
        901,
        902,
        &desc,
        &mut state,
        unbound_input::HitLayer::TransientPopup,
        10,
        &mut out_idle,
        None,
    );
    assert_eq!(out_idle.primitives.len(), 1);
    assert_eq!(out_idle.icons.len(), 1);
    assert_eq!(out_idle.sub_hits.len(), 1);
    assert_eq!(out_idle.overlays.len(), 0);
    assert_eq!(
        out_idle.primitives[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );

    assert!(state.update_pointer(trigger_rect.center(), 1000));
    assert!(state.open);
    let mut out_open = WidgetOutput::default();
    emit_shortcut_hint_popover_into_output_with_text_ctx(
        901,
        902,
        &desc,
        &mut state,
        unbound_input::HitLayer::TransientPopup,
        10,
        &mut out_open,
        None,
    );
    assert_eq!(
        out_open.primitives.len(),
        out_idle.primitives.len(),
        "embedded trigger button must keep constant 1-slot primitive count"
    );
    assert_eq!(
        out_open.primitives[0].fill_token_or_uv,
        u32::from(Token::HOVER.raw())
    );
    assert_eq!(out_open.overlays.len(), 1);
    assert_eq!(out_open.overlays[0].key, 902);
    assert_eq!(out_open.overlays[0].nested_level, 1);
    assert!(out_open.overlays[0].surface_chrome.is_some());
}

#[test]
fn issue_2267_shortcut_hint_popover_defaults_plain_and_aligns_shortcut_column_left() {
    let trigger = Rect::new(360.0, 360.0, 28.0, 28.0);
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let desc = ShortcutHintPopoverDesc::new(trigger, viewport)
        .with_title("Keyboard shortcuts")
        .with_items(vec![
            ShortcutHintItem::new("Settings", "Ctrl+,"),
            ShortcutHintItem::new("Command Palette", "Ctrl+Shift+P"),
            ShortcutHintItem::new("Quick Open", "Ctrl+P"),
        ]);

    assert_eq!(desc.kbd_variant, unbound_widgets::kbd::KbdVariant::Plain);

    let layout =
        compute_shortcut_hint_popover_layout_with_shaper(&desc, &mut mock_cjk_aware_shaper);
    assert_eq!(layout.rows.len(), 3);
    let col_x = layout.rows[0].hint_rect.origin.x;
    for (idx, row) in layout.rows.iter().enumerate() {
        assert!(
            (row.hint_rect.origin.x - col_x).abs() < 0.01,
            "row {idx} hint_rect.origin.x ({:.2}) must equal shared column x ({col_x:.2})",
            row.hint_rect.origin.x
        );
        assert!(
            row.label_rect.max().x + SHORTCUT_HINT_POPOVER_ROW_GAP <= row.hint_rect.origin.x + 0.5,
            "row {idx} label overlapped aligned shortcut column"
        );
        assert!(
            row.hint_rect.max().x <= layout.popover_rect.max().x + 0.5,
            "row {idx} hint exceeded popover right edge"
        );
    }
}
