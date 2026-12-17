//! 工单 #2136（ADR-0142）：通用控件族尺寸契约、Select/Combobox 实测宽与弹层解耦契约测试。
//!
//! 覆盖：
//! - UTF-8 中英文混排实测宽度（废除 `s.len()` 字节数误判）与 `FitLongestClamped [140.0, 260.0]`；
//! - 四层宽度优先级：显式窄宽不被 `.max()` 撑破，且触发器超宽省略不压盖右侧下拉箭头；
//! - `SelectDesc` / `ComboboxDesc` 弹层宽度解耦与靠右触发右缘对齐防越界（同时兼容无 `TextCtx` 几何路径）；
//! - 表单输入控件默认高度统一对齐 `INPUT_HEIGHT (32.0)`；
//! - `Select` / `Combobox` / `Switch` / `TextInput` / `ReadOnlyInput` / `Slider` / `Button` 的 Zero Layout Shift 与尺寸契约。

use unbound_gpu::data::PrimType;
use unbound_math::Rect;
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::typography::geometry::INPUT_HEIGHT;
use unbound_widgets::button::ButtonDesc;
use unbound_widgets::combobox::{
    COMBO_MAX_WIDTH, COMBO_MIN_WIDTH, COMBO_POPUP_CHROME_X, ComboItem, ComboboxDesc, ComboboxState,
};
use unbound_widgets::copy_button::{READ_ONLY_INPUT_DEFAULT_WIDTH, ReadOnlyInputDesc};
use unbound_widgets::ergonomics::{TextCtx, UiWidget};
use unbound_widgets::number_input::{NUMBER_INPUT_DEFAULT_WIDTH, NumberInputDesc};
use unbound_widgets::overlay::{Placement, TOOLTIP_VIEWPORT_MARGIN};
use unbound_widgets::select::{
    SELECT_MAX_WIDTH, SELECT_MIN_WIDTH, SELECT_POPUP_CHROME_X, SELECT_POPUP_MARGIN, SelectDesc,
    SelectState,
};
use unbound_widgets::slider::{SLIDER_DEFAULT_LENGTH, SliderDesc};
use unbound_widgets::switch::SwitchDesc;
use unbound_widgets::text_input::{TEXT_INPUT_DEFAULT_WIDTH, TextInputDesc};
use unbound_widgets::{ControlState, WidgetOutput};

fn with_text_ctx<R>(f: impl FnOnce(&mut TextCtx<'_>) -> R) -> R {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    f(&mut ctx)
}

fn max_glyph_right_x(out: &WidgetOutput) -> f32 {
    out.primitives
        .iter()
        .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
        .map(|p| p.local_pos[0] + p.size[0])
        .fold(0.0_f32, f32::max)
}

#[test]
fn select_and_combobox_utf8_real_measure_beats_byte_length_and_clamps_range() {
    with_text_ctx(|ctx| {
        // 6 个汉字 UTF-8 占 18 字节，但 17 个宽字母 "WWWWWWWWWWWWWWWWW" 仅 17 字节却视觉更宽。
        let cjk = "中文六个字哦"; // lang-ok: UTF-8 CJK visual width fixture (18 bytes)
        let wide_ascii = "WWWWWWWWWWWWWWWWW"; // 17 bytes
        assert!(cjk.len() > wide_ascii.len());

        let cjk_w = ctx.measure_line(cjk, 14.0, 400).x;
        let ascii_w = ctx.measure_line(wide_ascii, 14.0, 400).x;
        assert!(
            ascii_w > cjk_w,
            "wide ASCII ({ascii_w}) must measure wider than shorter-visual CJK ({cjk_w})"
        );

        let select_both = SelectDesc::options([cjk, wide_ascii]);
        let select_ascii_only = SelectDesc::options([wide_ascii]);
        assert!(
            (select_both.intrinsic_size(ctx).x - select_ascii_only.intrinsic_size(ctx).x).abs()
                < 1e-3,
            "SelectDesc must pick visually widest option via real measurement, not max UTF-8 byte len"
        );

        let combo_both = ComboboxDesc::options(vec![
            ComboItem::new("cjk", cjk),
            ComboItem::new("ascii", wide_ascii),
        ]);
        let combo_ascii_only = ComboboxDesc::options(vec![ComboItem::new("ascii", wide_ascii)]);
        assert!(
            (combo_both.intrinsic_size(ctx).x - combo_ascii_only.intrinsic_size(ctx).x).abs()
                < 1e-3,
            "ComboboxDesc must pick visually widest option via real measurement"
        );

        // FitLongestClamped [140.0, 260.0] 下限与上限钳制验证
        let short_select = SelectDesc::options(["A", "B"]);
        assert!((short_select.intrinsic_size(ctx).x - SELECT_MIN_WIDTH).abs() < 1e-3);

        let huge_label = "Ultra Long Option Label That Definitely Exceeds Two Hundred Sixty Pixels By A Wide Margin";
        let long_select = SelectDesc::options(["Short", huge_label]);
        assert!((long_select.intrinsic_size(ctx).x - SELECT_MAX_WIDTH).abs() < 1e-3);

        let short_combo = ComboboxDesc::options(vec![ComboItem::new("a", "A")]);
        assert!((short_combo.intrinsic_size(ctx).x - COMBO_MIN_WIDTH).abs() < 1e-3);

        let long_combo = ComboboxDesc::options(vec![ComboItem::new("long", huge_label)]);
        assert!((long_combo.intrinsic_size(ctx).x - COMBO_MAX_WIDTH).abs() < 1e-3);
    });
}

#[test]
fn explicit_width_never_expanded_and_narrow_trigger_ellipsizes_before_chevron() {
    with_text_ctx(|ctx| {
        let long_opt = "Extremely Long Configuration Option Name That Must Ellipsize Cleanly";

        // 1. 描述符显式窄宽不得被 intrinsic_size 的 .max() 撑破
        let narrow_select = SelectDesc::options([long_opt])
            .selected(0)
            .with_width(104.0);
        assert!((narrow_select.intrinsic_size(ctx).x - 104.0).abs() < 1e-3);

        let narrow_combo =
            ComboboxDesc::options(vec![ComboItem::new("l", long_opt)]).with_width(104.0);
        assert!((narrow_combo.intrinsic_size(ctx).x - 104.0).abs() < 1e-3);

        let narrow_input = TextInputDesc::new(Rect::new(0.0, 0.0, 96.0, 32.0)).with_value(long_opt);
        assert!((narrow_input.intrinsic_size(ctx).x - 96.0).abs() < 1e-3);

        let narrow_ro = ReadOnlyInputDesc::new(Rect::new(0.0, 0.0, 110.0, 32.0), long_opt);
        assert!((narrow_ro.intrinsic_size(ctx).x - 110.0).abs() < 1e-3);

        let narrow_slider = SliderDesc::new(Rect::new(0.0, 0.0, 108.0, 32.0), "", 50.0, 0.0, 100.0);
        assert!((narrow_slider.intrinsic_size(ctx).x - 108.0).abs() < 1e-3);

        let narrow_num = NumberInputDesc::new(Rect::new(0.0, 0.0, 84.0, 32.0), 0.0, 100.0);
        assert!((narrow_num.intrinsic_size(ctx).x - 84.0).abs() < 1e-3);

        // 2. 窄触发器绘制超长文本必须省略截断，且字形右缘不得进入下拉箭头区（箭头左缘在 max_x - 24.0）
        let rect = Rect::new(40.0, 20.0, 104.0, INPUT_HEIGHT);
        let chevron_left_x = rect.max().x - 24.0;

        let sel_state = narrow_select.initial_state();
        let sel_out =
            narrow_select.emit_laid_out(1, rect, ControlState::default(), &sel_state, ctx);
        let sel_glyph_max_x = max_glyph_right_x(&sel_out);
        assert!(
            sel_glyph_max_x > rect.origin.x,
            "Select must emit visible ellipsized glyphs"
        );
        assert!(
            sel_glyph_max_x <= chevron_left_x + 0.5,
            "Select ellipsized text ({sel_glyph_max_x}) must not collide with chevron left ({chevron_left_x})"
        );

        let mut combo_state = ComboboxState::new(&narrow_combo);
        combo_state.open(&narrow_combo);
        let _ = combo_state.accept(&narrow_combo);
        let combo_out =
            narrow_combo.emit_laid_out(2, rect, ControlState::default(), &combo_state, ctx);
        let combo_glyph_max_x = max_glyph_right_x(&combo_out);
        assert!(
            combo_glyph_max_x > rect.origin.x,
            "Combobox must emit visible ellipsized glyphs"
        );
        assert!(
            combo_glyph_max_x <= chevron_left_x + 0.5,
            "Combobox ellipsized text ({combo_glyph_max_x}) must not collide with chevron left ({chevron_left_x})"
        );
    });
}

#[test]
fn select_and_combobox_popup_width_decoupled_and_right_aligned_near_edge() {
    with_text_ctx(|ctx| {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let long_option =
            "Hardware Accelerated Compositor With Dynamic Frame Pacing And Adaptive Sync";

        // 模拟设置页右侧 45px 处的 200px 触发器（右缘 = 800 - 45 = 755）
        let right_trigger = Rect::new(555.0, 120.0, 200.0, INPUT_HEIGHT);
        let select = SelectDesc::new(
            right_trigger,
            vec!["Auto".into(), long_option.into(), "Manual".into()],
        );
        let mut sel_state = SelectState::new();
        sel_state.selected = Some(0);

        let measured_sel = select.measure_longest_option_width(ctx);
        let expected_sel_w = (measured_sel.ceil() + SELECT_POPUP_CHROME_X)
            .max(right_trigger.width())
            .min(viewport.width() - SELECT_POPUP_MARGIN * 2.0);
        assert!(
            expected_sel_w > right_trigger.width(),
            "long option must decouple popup width beyond 200px trigger"
        );

        let sel_menu = select.menu_with_text_ctx(&sel_state, viewport, ctx);
        assert!((sel_menu.rect.width() - expected_sel_w).abs() < 0.01);
        assert!(sel_menu.rect.origin.x >= viewport.origin.x + SELECT_POPUP_MARGIN - 0.01);
        assert!(sel_menu.rect.max().x <= viewport.max().x - SELECT_POPUP_MARGIN + 0.01);
        // 向右延展越界时优先右缘对齐触发器向左延展
        assert!(
            (sel_menu.rect.max().x - right_trigger.max().x).abs() < 0.01,
            "Select popup near right edge ({}) should right-align with trigger ({})",
            sel_menu.rect.max().x,
            right_trigger.max().x
        );

        // Combobox 同套解耦与靠右防越界契约
        let combo = ComboboxDesc::new(
            right_trigger,
            vec![
                ComboItem::new("auto", "Auto"),
                ComboItem::new("long", long_option),
            ],
        );
        let measured_combo = combo.measure_longest_option_width(ctx);
        let expected_combo_w = (measured_combo.ceil() + COMBO_POPUP_CHROME_X)
            .max(right_trigger.width())
            .min(viewport.width() - TOOLTIP_VIEWPORT_MARGIN * 2.0);
        let placed_combo = combo.placed_popup_with_text_ctx(viewport, ctx);
        assert_eq!(placed_combo.chosen_placement, Placement::BottomEnd);
        assert!((placed_combo.rect.width() - expected_combo_w).abs() < 0.01);
        assert!(placed_combo.rect.origin.x >= viewport.origin.x + TOOLTIP_VIEWPORT_MARGIN - 0.01);
        assert!(placed_combo.rect.max().x <= viewport.max().x - TOOLTIP_VIEWPORT_MARGIN + 0.01);
        assert!(
            (placed_combo.rect.max().x - right_trigger.max().x).abs() < 0.01,
            "Combobox popup near right edge ({}) should right-align with trigger ({})",
            placed_combo.rect.max().x,
            right_trigger.max().x
        );

        // 极窄视口下弹层宽度严格受 viewport_safe_w 钳制
        let tiny_vp = Rect::new(0.0, 0.0, 280.0, 400.0);
        let tiny_sel_menu = select.menu_with_text_ctx(&sel_state, tiny_vp, ctx);
        assert!(tiny_sel_menu.rect.width() <= tiny_vp.width() - SELECT_POPUP_MARGIN * 2.0 + 0.01);
        assert!(tiny_sel_menu.rect.origin.x >= SELECT_POPUP_MARGIN - 0.01);
        assert!(tiny_sel_menu.rect.max().x <= tiny_vp.max().x - SELECT_POPUP_MARGIN + 0.01);
    });
}

#[test]
fn select_and_combobox_geometry_only_popup_paths_remain_backwards_compatible() {
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let trigger = Rect::new(20.0, 40.0, 180.0, INPUT_HEIGHT);

    let select = SelectDesc::new(trigger, vec!["Short".into(), "Much Longer Label".into()]);
    let menu = select.menu(&SelectState::new(), viewport);
    assert!((menu.rect.width() - trigger.width()).abs() < 1e-4);

    let combo = ComboboxDesc::new(
        trigger,
        vec![
            ComboItem::new("a", "Short"),
            ComboItem::new("b", "Much Longer Label"),
        ],
    );
    let popup = combo.popup_rect(viewport);
    assert!((popup.width() - trigger.width()).abs() < 1e-4);
}

#[test]
fn form_controls_share_input_height_32_and_stable_default_widths() {
    with_text_ctx(|ctx| {
        let sel = SelectDesc::options(["A", "B"]);
        let combo = ComboboxDesc::options(vec![ComboItem::new("a", "A")]);
        let input = TextInputDesc::text("");
        let num = NumberInputDesc::new(Rect::ZERO, 0.0, 100.0);
        let ro = ReadOnlyInputDesc::new(Rect::ZERO, "short");

        assert!((sel.intrinsic_size(ctx).y - INPUT_HEIGHT).abs() < 1e-4);
        assert!((combo.intrinsic_size(ctx).y - INPUT_HEIGHT).abs() < 1e-4);
        assert!((input.intrinsic_size(ctx).y - INPUT_HEIGHT).abs() < 1e-4);
        assert!((num.intrinsic_size(ctx).y - INPUT_HEIGHT).abs() < 1e-4);
        assert!((ro.intrinsic_size(ctx).y - INPUT_HEIGHT).abs() < 1e-4);

        assert!((input.intrinsic_size(ctx).x - TEXT_INPUT_DEFAULT_WIDTH).abs() < 1e-4);
        assert!((ro.intrinsic_size(ctx).x - READ_ONLY_INPUT_DEFAULT_WIDTH).abs() < 1e-4);
        assert!((num.intrinsic_size(ctx).x - NUMBER_INPUT_DEFAULT_WIDTH).abs() < 1e-4);
    });
}

#[test]
fn zero_layout_shift_across_select_combobox_switch_text_input_read_only_slider_and_button_sizing() {
    with_text_ctx(|ctx| {
        // 1. Select：切换任意选中项前后宽度变化严格 0.0px
        let sel_a = SelectDesc::options(["On", "Unlimited (Keep Normal Cap)", "Auto"]).selected(0);
        let sel_b = SelectDesc::options(["On", "Unlimited (Keep Normal Cap)", "Auto"]).selected(1);
        assert!((sel_a.intrinsic_size(ctx).x - sel_b.intrinsic_size(ctx).x).abs() == 0.0);

        // 2. Combobox：状态切换前后描述符固有宽度严格不变
        let combo = ComboboxDesc::options(vec![
            ComboItem::new("s", "Short"),
            ComboItem::new("l", "Longer Option Label"),
        ]);
        let w_before = combo.intrinsic_size(ctx).x;
        let mut combo_state = ComboboxState::new(&combo);
        combo_state.open(&combo);
        let _ = combo_state.accept(&combo);
        let w_after = combo.intrinsic_size(ctx).x;
        assert!((w_before - w_after).abs() == 0.0);

        // 3. Switch：开/关切换前后宽度变化严格 0.0px
        let sw_off = SwitchDesc::new(Rect::ZERO, "")
            .with_state_labels("Enabled State", "Off")
            .with_on(false);
        let sw_on = SwitchDesc::new(Rect::ZERO, "")
            .with_state_labels("Enabled State", "Off")
            .with_on(true);
        assert!((sw_off.intrinsic_size(ctx).x - sw_on.intrinsic_size(ctx).x).abs() == 0.0);

        // 4. TextInput：输入任意长度文本前后宽度变化严格 0.0px（固定 200.0）
        let ti_empty = TextInputDesc::text("");
        let ti_short = TextInputDesc::text("hi");
        let ti_long = TextInputDesc::text(
            "https://very-long-hostname.example.com/api/v2/settings/configuration/payload",
        );
        assert!((ti_empty.intrinsic_size(ctx).x - TEXT_INPUT_DEFAULT_WIDTH).abs() == 0.0);
        assert!((ti_short.intrinsic_size(ctx).x - TEXT_INPUT_DEFAULT_WIDTH).abs() == 0.0);
        assert!((ti_long.intrinsic_size(ctx).x - TEXT_INPUT_DEFAULT_WIDTH).abs() == 0.0);

        // 5. ReadOnlyInput：值长短变化前后宽度变化严格 0.0px（固定 220.0）
        let ro_short = ReadOnlyInputDesc::new(Rect::ZERO, "v1");
        let ro_long = ReadOnlyInputDesc::new(
            Rect::ZERO,
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        assert!((ro_short.intrinsic_size(ctx).x - READ_ONLY_INPUT_DEFAULT_WIDTH).abs() == 0.0);
        assert!((ro_long.intrinsic_size(ctx).x - READ_ONLY_INPUT_DEFAULT_WIDTH).abs() == 0.0);

        // 6. Slider：数值变化前后宽度变化严格 0.0px（固定 160.0）
        let sl_low = SliderDesc::new(Rect::ZERO, "", 0.0, 0.0, 100.0);
        let sl_high = SliderDesc::new(Rect::ZERO, "", 100.0, 0.0, 100.0);
        assert!((sl_low.intrinsic_size(ctx).x - SLIDER_DEFAULT_LENGTH).abs() == 0.0);
        assert!((sl_high.intrinsic_size(ctx).x - SLIDER_DEFAULT_LENGTH).abs() == 0.0);

        // 7. Button：保持内容自适应 + 最小宽下限
        let btn_short = ButtonDesc::new(Rect::ZERO, "OK");
        let btn_long = ButtonDesc::new(Rect::ZERO, "Restore Default Configuration");
        assert!(btn_short.intrinsic_size(ctx).x >= 26.0);
        assert!(btn_long.intrinsic_size(ctx).x > btn_short.intrinsic_size(ctx).x);
    });
}
