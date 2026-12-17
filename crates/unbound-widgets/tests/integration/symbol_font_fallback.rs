//! 命令栏、应用栏、日历选择器与评分控件的符号字体回退与 24 态契约测试。
//!
//! 通过 [`unbound_text::SymbolFontPolicy::Disabled`] 在任意无头宿主上强制走统一矢量回退路径，
//! 验证上述控件在无符号字体环境下零 panic、发射正确的 [`FluentIcon`] 延迟图标指令，
//! 并在经 [`IconEmitContext`] 解析后保持跨 24 种 [`ControlState`] 的图元数量恒定不变量。

use unbound_gpu::data::PrimType;
use unbound_icons::IconAtlas;
use unbound_math::Rect;
use unbound_text::{GlyphCache, SymbolFontPolicy, TextEngine};
use unbound_widgets::slot_fixture::{
    CANONICAL_APP_BAR_BUTTON_HEIGHT, CANONICAL_APP_BAR_BUTTON_WIDTH,
    CANONICAL_APP_BAR_TOGGLE_BUTTON_HEIGHT, CANONICAL_APP_BAR_TOGGLE_BUTTON_WIDTH, FixtureState,
    emit_canonical_app_bar_button_fixture, emit_canonical_app_bar_toggle_button_fixture,
    emit_canonical_command_bar_fixture,
};
use unbound_widgets::{
    CALENDAR_DATE_PICKER_HEIGHT, CalendarDatePickerDesc, CalendarDatePickerState,
    CalendarSelectionMode, CalendarState, ControlState, DatePickerDesc, FluentIcon,
    IconEmitContext, IconSource, NaiveDate, PointerPhase, RatingDesc, TextCtx, UiWidget,
    WidgetOutput, emit_calendar_view, emit_rating, render_rating_with_text,
};

/// 构造无头测试用的文本上下文。
fn with_test_ctx<F, R>(f: F) -> R
where
    F: FnOnce(&mut TextCtx<'_>) -> R,
{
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

/// 生成 24 种交互态组合（3 指针阶段 × 2 聚焦 × 2 禁用 × 2 选中）。
fn all_control_states() -> Vec<ControlState> {
    let mut states = Vec::with_capacity(24);
    for phase in [
        PointerPhase::Idle,
        PointerPhase::Hovered,
        PointerPhase::Pressed,
    ] {
        for focused in [false, true] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    states.push(ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected,
                    });
                }
            }
        }
    }
    states
}

/// 校验所有引用载荷的图元（字形、图像、曲线）索引均未越界。
fn assert_payload_indices_in_bounds(out: &WidgetOutput) {
    for prim in &out.primitives {
        if matches!(
            prim.prim_type(),
            PrimType::Glyph | PrimType::GlyphColor | PrimType::Image | PrimType::Curve
        ) {
            assert!(
                (prim.extra_payload_idx as usize) < out.payloads.len(),
                "primitive {:?} payload index {} out of bounds (len {})",
                prim.prim_type(),
                prim.extra_payload_idx,
                out.payloads.len()
            );
        }
    }
}

#[test]
fn command_bar_falls_back_to_save_folder_open_ellipsis_when_symbol_font_disabled() {
    with_test_ctx(|text_ctx| {
        text_ctx
            .engine
            .set_symbol_font_policy(SymbolFontPolicy::Disabled);
        assert!(!text_ctx.has_symbol_font());

        let rect = Rect::new(0.0, 0.0, 320.0, 48.0);
        let mut normal =
            emit_canonical_command_bar_fixture(rect, FixtureState::normal(), text_ctx, 100);
        let mut disabled =
            emit_canonical_command_bar_fixture(rect, FixtureState::disabled(), text_ctx, 100);

        // Save + FolderOpen + Ellipsis 三枚延迟矢量图标指令，外加 1 枚竖向分隔线图元。
        assert_eq!(normal.output.icons.len(), 3);
        assert_eq!(disabled.output.icons.len(), 3);
        assert_eq!(
            normal.output.icons[0].source,
            IconSource::fluent(FluentIcon::Save)
        );
        assert_eq!(
            normal.output.icons[1].source,
            IconSource::fluent(FluentIcon::FolderOpen)
        );
        assert_eq!(
            normal.output.icons[2].source,
            IconSource::fluent(FluentIcon::Ellipsis)
        );
        assert_eq!(normal.output.primitives.len(), 1);
        assert_eq!(disabled.output.primitives.len(), 1);
        assert!(
            normal
                .output
                .primitives
                .iter()
                .all(|p| p.prim_type() != PrimType::Glyph && p.prim_type() != PrimType::GlyphColor),
            "CommandBar must not emit symbol glyphs when symbol font is disabled"
        );

        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);
        icon_ctx.resolve_widget_output(
            &mut normal.output,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        icon_ctx.resolve_widget_output(
            &mut disabled.output,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        assert_payload_indices_in_bounds(&normal.output);
        assert_payload_indices_in_bounds(&disabled.output);
        assert_eq!(normal.output.primitives.len(), 4);
        assert_eq!(disabled.output.primitives.len(), 4);
    });
}

#[test]
fn app_bar_button_and_toggle_fall_back_to_save_and_bold_when_symbol_font_disabled() {
    with_test_ctx(|text_ctx| {
        text_ctx
            .engine
            .set_symbol_font_policy(SymbolFontPolicy::Disabled);
        assert!(!text_ctx.has_symbol_font());

        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);

        let btn_rect = Rect::new(
            0.0,
            0.0,
            CANONICAL_APP_BAR_BUTTON_WIDTH,
            CANONICAL_APP_BAR_BUTTON_HEIGHT,
        );
        let mut btn_normal =
            emit_canonical_app_bar_button_fixture(btn_rect, FixtureState::normal(), text_ctx, 100);
        let mut btn_disabled = emit_canonical_app_bar_button_fixture(
            btn_rect,
            FixtureState::disabled(),
            text_ctx,
            100,
        );
        assert_eq!(btn_normal.output.icons.len(), 1);
        assert_eq!(
            btn_normal.output.icons[0].source,
            IconSource::fluent(FluentIcon::Save),
            "AppBarButton must fall back to FluentIcon::Save"
        );
        assert_eq!(btn_disabled.output.icons.len(), 1);
        icon_ctx.resolve_widget_output(
            &mut btn_normal.output,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        icon_ctx.resolve_widget_output(
            &mut btn_disabled.output,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        assert_payload_indices_in_bounds(&btn_normal.output);
        assert_payload_indices_in_bounds(&btn_disabled.output);
        assert_eq!(
            btn_normal.output.primitives.len(),
            btn_disabled.output.primitives.len()
        );

        let toggle_rect = Rect::new(
            0.0,
            0.0,
            CANONICAL_APP_BAR_TOGGLE_BUTTON_WIDTH,
            CANONICAL_APP_BAR_TOGGLE_BUTTON_HEIGHT,
        );
        let mut toggle_normal = emit_canonical_app_bar_toggle_button_fixture(
            toggle_rect,
            FixtureState::normal(),
            text_ctx,
            100,
        );
        let mut toggle_checked = emit_canonical_app_bar_toggle_button_fixture(
            toggle_rect,
            FixtureState::checked(),
            text_ctx,
            100,
        );
        let mut toggle_disabled = emit_canonical_app_bar_toggle_button_fixture(
            toggle_rect,
            FixtureState::disabled(),
            text_ctx,
            100,
        );

        for (name, out) in [
            ("normal", &mut toggle_normal.output),
            ("checked", &mut toggle_checked.output),
            ("disabled", &mut toggle_disabled.output),
        ] {
            assert_eq!(
                out.icons.len(),
                1,
                "AppBarToggleButton ({name}) must emit 1 fallback icon command"
            );
            assert_eq!(
                out.icons[0].source,
                IconSource::fluent(FluentIcon::Bold),
                "AppBarToggleButton ({name}) must fall back to FluentIcon::Bold"
            );
            icon_ctx
                .resolve_widget_output(out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
            assert_payload_indices_in_bounds(out);
        }
        assert_eq!(
            toggle_normal.output.primitives.len(),
            toggle_checked.output.primitives.len()
        );
        assert_eq!(
            toggle_normal.output.primitives.len(),
            toggle_disabled.output.primitives.len()
        );
    });
}

#[test]
fn calendar_date_picker_falls_back_to_calendar_icon_and_keeps_24_state_invariant() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(16.0, 16.0, 200.0, CALENDAR_DATE_PICKER_HEIGHT);
        let desc = CalendarDatePickerDesc::new(rect).with_placeholder("Select a date");
        let state = CalendarDatePickerState::with_date(
            NaiveDate::new(2024, 4, 15).expect("valid parity date"),
        );
        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);

        // 1. 禁用符号字体路径：验证回退 FluentIcon::Calendar 与 24 态恒定图元数。
        text_ctx
            .engine
            .set_symbol_font_policy(SymbolFontPolicy::Disabled);
        let mut disabled_policy_counts = Vec::with_capacity(24);
        for control in all_control_states() {
            let mut out = desc.emit_laid_out(1, rect, control, &state, text_ctx);
            assert_eq!(
                out.icons.len(),
                1,
                "CalendarDatePicker must emit 1 fallback icon command when symbol font is disabled"
            );
            assert_eq!(
                out.icons[0].source,
                IconSource::fluent(FluentIcon::Calendar),
                "CalendarDatePicker must fall back to FluentIcon::Calendar"
            );
            let non_glyph = out
                .primitives
                .iter()
                .filter(|p| {
                    p.prim_type() != PrimType::Glyph && p.prim_type() != PrimType::GlyphColor
                })
                .count();
            assert_eq!(non_glyph, 3);
            icon_ctx.resolve_widget_output(
                &mut out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            assert_payload_indices_in_bounds(&out);
            disabled_policy_counts.push(out.primitives.len());
        }
        assert!(
            disabled_policy_counts.windows(2).all(|w| w[0] == w[1]),
            "CalendarDatePicker 24-state primitive count drifted under Disabled policy: {disabled_policy_counts:?}"
        );

        // 2. 默认 Auto 策略路径：无论宿主是否安装符号字体，24 态图元数均必须恒定且载荷索引有效。
        text_ctx
            .engine
            .set_symbol_font_policy(SymbolFontPolicy::Auto);
        let mut auto_policy_counts = Vec::with_capacity(24);
        for control in all_control_states() {
            let mut out = desc.emit_laid_out(1, rect, control, &state, text_ctx);
            icon_ctx.resolve_widget_output(
                &mut out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            assert_payload_indices_in_bounds(&out);
            auto_policy_counts.push(out.primitives.len());
        }
        assert!(
            auto_policy_counts.windows(2).all(|w| w[0] == w[1]),
            "CalendarDatePicker 24-state primitive count drifted under Auto policy: {auto_policy_counts:?}"
        );
    });
}

#[test]
fn rating_emits_star_vectors_and_keeps_24_state_invariant() {
    with_test_ctx(|text_ctx| {
        text_ctx
            .engine
            .set_symbol_font_policy(SymbolFontPolicy::Disabled);

        let desc = RatingDesc::new(Rect::new(0.0, 0.0, 160.0, 32.0), 3.5);
        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);

        let mut direct_counts = Vec::with_capacity(24);
        let mut with_text_counts = Vec::with_capacity(24);
        for control in all_control_states() {
            let mut direct = emit_rating(1, &desc, control);
            let mut with_text = render_rating_with_text(1, &desc, control, text_ctx);

            // 3.5 分在 allow_half=true 下产生 4 枚实心星 + 1 枚空心星延迟图标指令，
            // 外加底板 1 枚基础图元（焦点框由声明式 FocusVisualSpec 承担）。
            assert_eq!(direct.primitives.len(), 1);
            assert_eq!(with_text.primitives.len(), 1);
            assert_eq!(direct.icons.len(), 5);
            assert_eq!(with_text.icons.len(), 5);
            let filled_count = direct
                .icons
                .iter()
                .filter(|cmd| cmd.source == IconSource::fluent(FluentIcon::StarFilled))
                .count();
            let outline_count = direct
                .icons
                .iter()
                .filter(|cmd| cmd.source == IconSource::fluent(FluentIcon::Star))
                .count();
            assert_eq!(filled_count, 4);
            assert_eq!(outline_count, 1);

            icon_ctx.resolve_widget_output(
                &mut direct,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            icon_ctx.resolve_widget_output(
                &mut with_text,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );

            assert_payload_indices_in_bounds(&direct);
            assert_payload_indices_in_bounds(&with_text);
            assert_eq!(direct.primitives.len(), 6);
            assert_eq!(with_text.primitives.len(), 6);

            direct_counts.push(direct.primitives.len());
            with_text_counts.push(with_text.primitives.len());
        }
        assert!(direct_counts.windows(2).all(|w| w[0] == w[1]));
        assert!(with_text_counts.windows(2).all(|w| w[0] == w[1]));
    });
}

#[test]
fn calendar_view_falls_back_to_chevron_icons_and_keeps_24_state_invariant() {
    with_test_ctx(|text_ctx| {
        let rect = Rect::new(16.0, 16.0, 300.0, 260.0);
        let desc = DatePickerDesc::new(rect).with_z(100);
        let fixed_date = NaiveDate::new(2026, 1, 15).expect("valid calendar date");
        let mut state = CalendarState::new(fixed_date, CalendarSelectionMode::Single);
        state.is_today_highlighted = false;
        state.select(fixed_date);

        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);

        // 固定非字形基数：外框 2 + 头部分隔线 1 + 标题底板 1 + 上下翻页按钮底板 2 +
        // 42 格 × 3 恒定层（126）= 132（外框与单元格焦点均由声明式 FocusVisualSpec 承担）。
        let expected_base_non_glyph = 132;

        // 1. 强制回退路径（Disabled）：上下翻页按钮回退至 FluentIcon::ChevronUp / ChevronDown，
        //    无缺字、载荷索引有效且 24 态图元数量恒定。
        text_ctx
            .engine
            .set_symbol_font_policy(SymbolFontPolicy::Disabled);
        assert!(!text_ctx.has_symbol_font());
        let mut disabled_policy_counts = Vec::with_capacity(24);
        for control in all_control_states() {
            let mut out = emit_calendar_view(1, &desc, &state, control, text_ctx);
            assert_eq!(
                out.icons.len(),
                2,
                "CalendarView must fall back to 2 chevron icon commands when symbol font is disabled"
            );
            assert_eq!(
                out.icons[0].source,
                IconSource::fluent(FluentIcon::ChevronUp)
            );
            assert_eq!(
                out.icons[1].source,
                IconSource::fluent(FluentIcon::ChevronDown)
            );
            let non_glyph = out
                .primitives
                .iter()
                .filter(|p| {
                    p.prim_type() != PrimType::Glyph && p.prim_type() != PrimType::GlyphColor
                })
                .count();
            assert_eq!(non_glyph, expected_base_non_glyph);

            icon_ctx.resolve_widget_output(
                &mut out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            assert_payload_indices_in_bounds(&out);
            disabled_policy_counts.push(out.primitives.len());
        }
        assert!(
            disabled_policy_counts.windows(2).all(|w| w[0] == w[1]),
            "CalendarView 24-state primitive count drifted under Disabled policy: {disabled_policy_counts:?}"
        );

        // 2. 系统路径（Auto）：若宿主提供符号字体则走原生字形，否则无缝回退统一矢量图标，
        //    且双路径下均无缺字、载荷合法、24 态图元数量恒定。
        text_ctx
            .engine
            .set_symbol_font_policy(SymbolFontPolicy::Auto);
        let has_sys_symbol = text_ctx.has_symbol_font();
        let mut auto_policy_counts = Vec::with_capacity(24);
        for control in all_control_states() {
            let mut out = emit_calendar_view(1, &desc, &state, control, text_ctx);
            if has_sys_symbol {
                assert!(
                    out.icons.is_empty(),
                    "CalendarView should use system symbol glyphs when symbol font is available"
                );
            } else {
                assert_eq!(
                    out.icons.len(),
                    2,
                    "CalendarView must fall back to FluentIcon chevrons when system symbol font is unavailable"
                );
            }
            icon_ctx.resolve_widget_output(
                &mut out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            assert_payload_indices_in_bounds(&out);
            let glyph_count = out
                .primitives
                .iter()
                .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
                .count();
            assert!(
                glyph_count > 0,
                "CalendarView must always emit header and day text glyphs"
            );
            auto_policy_counts.push(out.primitives.len());
        }
        assert!(
            auto_policy_counts.windows(2).all(|w| w[0] == w[1]),
            "CalendarView 24-state primitive count drifted under Auto policy: {auto_policy_counts:?}"
        );
    });
}
