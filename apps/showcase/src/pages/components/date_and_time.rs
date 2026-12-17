//! `date_and_time` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use unbound_math::Rect;
use unbound_theme::{
    DateTimeFormatter, SecondsOverride, TimeClockPreference, TimeSecondsPreference, WallTime,
};
use unbound_widgets::analog_clock::{AnalogClockDesc, emit_analog_clock_with_shaper};
use unbound_widgets::calendar_date_picker::{
    CALENDAR_DATE_PICKER_HEIGHT, CALENDAR_DATE_PICKER_PANEL_WIDTH, CalendarDatePickerDesc,
};
use unbound_widgets::date_picker::{
    CalendarSelectionMode, DatePickerDesc, days_in_month, emit_calendar_view,
};
use unbound_widgets::date_picker_wheel::{
    DATE_PICKER_WHEEL_PANEL_HEIGHT, DATE_PICKER_WHEEL_ROW_HEIGHT, DATE_PICKER_WHEEL_ROWS,
    DATE_PICKER_WHEEL_TRIGGER_HEIGHT, DatePickerColumnOrder, DatePickerMonthFormat,
    DatePickerWheelDesc, DatePickerWheelState, WheelColumn, emit_date_picker_wheel,
};
use unbound_widgets::time_picker::{TimePickerDesc, TimeValue, emit_time_picker};
use unbound_widgets::{PointerPhase, UiWidget, WidgetCatalogId};

use crate::canvas::{AlignX, AlignY};
use crate::pages::{DemoCtx, KnobSpec};

/// `CalendarView` 专属属性旋钮（前 5 项索引与 `shell.rs` 交互钩子保持对齐）。
const KNOBS_CALENDAR_VIEW: &[KnobSpec] = &[
    KnobSpec::segmented("SelectionMode", &["None", "Single", "Multiple", "Range"], 1),
    KnobSpec::segmented("DisplayMode", &["Month", "Year", "Decade"], 0),
    KnobSpec::segmented("FirstDayOfWeek", &["Sun", "Mon"], 0),
    KnobSpec::toggle("Today Highlight", true),
    KnobSpec::toggle("Blackout Dates", false),
    KnobSpec::toggle("Disabled", false),
];

/// `DateRangePicker` 专属属性旋钮（驱动区间日历视图）。
const KNOBS_DATE_RANGE_PICKER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("FirstDayOfWeek", &["Sun", "Mon"], 0),
    KnobSpec::toggle("Today Highlight", true),
    KnobSpec::toggle("Allow Blackout Span", false),
    KnobSpec::toggle("Blackout Dates", true),
];

/// `DatePicker`（三列滚轮日期选择器）专属属性旋钮。
const KNOBS_DATE_PICKER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Open Flyout", true),
    KnobSpec::segmented(
        "ColumnOrder",
        &["Auto", "M / D / Y", "Y / M / D", "D / M / Y"],
        0,
    ),
    KnobSpec::segmented("MonthFormat", &["Full Name", "Numeric"], 0),
    KnobSpec::slider("Day Offset", -15.0, 15.0, 1.0, 0.0, "d"),
];

/// `CalendarDatePicker`（折叠态日历触发器）专属属性旋钮。
const KNOBS_CALENDAR_DATE_PICKER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Open Flyout", false),
    KnobSpec::toggle("Has Date", true),
    KnobSpec::segmented(
        "Placeholder",
        &["Select a date", "Pick date", "Due date"],
        0,
    ),
    KnobSpec::slider("Radius", 0.0, 16.0, 2.0, 4.0, "px"),
];

/// `TimePicker`（时分秒选择器）专属属性旋钮。
const KNOBS_TIME_PICKER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Clock", &["Auto", "24h", "12h"], 0),
    KnobSpec::segmented("Seconds", &["Auto", "Show", "Hide"], 0),
    KnobSpec::segmented("Active Column", &["Hour", "Minute", "Second"], 0),
    KnobSpec::slider("Hour", 0.0, 23.0, 1.0, 14.0, "h"),
    KnobSpec::slider("Minute", 0.0, 59.0, 5.0, 30.0, "m"),
];

/// `AnalogClock`（模拟指针时钟）专属属性旋钮。
const KNOBS_ANALOG_CLOCK: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Show Digital", true),
    KnobSpec::slider("Hour", 0.0, 23.0, 1.0, 10.0, "h"),
    KnobSpec::slider("Minute", 0.0, 59.0, 1.0, 10.0, "m"),
    KnobSpec::slider("Second", 0.0, 59.0, 1.0, 30.0, "s"),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::CalendarView => Some(KNOBS_CALENDAR_VIEW),
        WidgetCatalogId::DateRangePicker => Some(KNOBS_DATE_RANGE_PICKER),
        WidgetCatalogId::DatePicker => Some(KNOBS_DATE_PICKER),
        WidgetCatalogId::CalendarDatePicker => Some(KNOBS_CALENDAR_DATE_PICKER),
        WidgetCatalogId::TimePicker => Some(KNOBS_TIME_PICKER),
        WidgetCatalogId::AnalogClock => Some(KNOBS_ANALOG_CLOCK),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::CalendarView => Some(
            "let desc = DatePickerDesc::new(rect).with_label(\"CalendarView\");\n\
             let mut state = CalendarState::new(today, CalendarSelectionMode::Single);\n\
             emit_calendar_view(node, &desc, &state, control, &mut text_ctx);",
        ),
        WidgetCatalogId::DateRangePicker => Some(
            "let desc = DatePickerDesc::new(rect).with_label(\"DateRangePicker\");\n\
             let mut state = CalendarState::new(today, CalendarSelectionMode::Range);\n\
             emit_calendar_view(node, &desc, &state, control, &mut text_ctx);",
        ),
        WidgetCatalogId::DatePicker => Some(
            "let desc = DatePickerWheelDesc::new(rect)\n\
                 .with_column_order(DatePickerColumnOrder::from_global_format())\n\
                 .with_month_format(DatePickerMonthFormat::FullName);\n\
             let state = DatePickerWheelState::new(2026, 11, 24).with_open(true);\n\
             emit_date_picker_wheel(node, &desc, &state, control, &mut glyphs);",
        ),
        WidgetCatalogId::CalendarDatePicker => Some(
            "let desc = CalendarDatePickerDesc::new(rect)\n\
                 .with_placeholder(\"Select a date\")\n\
                 .with_radius(4.0);\n\
             let state = CalendarDatePickerState::with_date(date);\n\
             UiWidget::emit_laid_out(&desc, node, rect, control, &state, &mut text_ctx);",
        ),
        WidgetCatalogId::TimePicker => Some(
            "let desc = TimePickerDesc::new(rect, TimeValue::new(14, 30, 0))\n\
                 .with_clock_format(TimeClockPreference::System)\n\
                 .with_seconds_display(TimeSecondsPreference::System);\n\
             emit_time_picker(node, &desc, control, &glyphs);",
        ),
        WidgetCatalogId::AnalogClock => Some(
            "let desc = AnalogClockDesc::new(rect, 10, 10, 30);\n\
             emit_analog_clock_with_shaper(node, &desc, control, |s, pos, sz| shape(s, pos, sz));",
        ),
        _ => None,
    }
}

/// 绘制组件卡片顶部标题与状态摘要，并计算居中舞台矩形。
fn prepare_stage(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId, subtitle: Option<&str>) -> Rect {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let title_text = match subtitle {
        Some(info) => format!("{} • {info}", id.module_name()),
        None => id.module_name().to_owned(),
    };
    ctx.canvas.text(
        &title_text,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 10.0,
            rect.size.x - 32.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    let pad_x = 24.0_f32;
    let stage = Rect::new(
        rect.origin.x + pad_x,
        rect.origin.y + 32.0,
        (rect.size.x - pad_x * 2.0).max(40.0),
        (rect.size.y - 40.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);
    stage
}

/// 计算 6×7 月历在当前舞台中完整展示且底部不裁剪的居中矩形。
fn calendar_stage_rect(stage: Rect) -> Rect {
    let cal_h = stage.size.y.clamp(280.0, 380.0);
    // 月历固定垂直开销为头部 50px + 分隔线 1px + 星期行 60px + 间距 2px + 底边距 4px = 117px，
    // 按 6 行正方形日格反推安全最大宽度，确保第 6 行在 420px 舞台内完整可见零裁剪。
    let max_w_for_six_rows = (((cal_h - 117.0).max(120.0) / 6.0) * 7.0 + 6.0).clamp(280.0, 360.0);
    let cal_w = stage.size.x.clamp(260.0, max_w_for_six_rows);
    let cal_x = stage.origin.x + ((stage.size.x - cal_w) * 0.5).max(0.0);
    let cal_y = stage.origin.y + ((stage.size.y - cal_h) * 0.5).max(0.0);
    Rect::new(cal_x, cal_y, cal_w, cal_h)
}

/// 渲染 `CalendarView` 真实交互日历。
fn render_calendar_view(ctx: &mut DemoCtx<'_, '_>) -> bool {
    let id = WidgetCatalogId::CalendarView;
    let formatter = DateTimeFormatter::from_global();
    let cal = &ctx.state.sandbox.calendar_view;
    let status = match cal.mode {
        CalendarSelectionMode::Range => cal
            .range()
            .map(|(a, b)| formatter.format_date_range(a.to_calendar_date(), b.to_calendar_date()))
            .or_else(|| cal.selected.map(|d| d.format_display(&formatter))),
        CalendarSelectionMode::Multiple => {
            if cal.selected_dates.is_empty() {
                None
            } else {
                Some(format!("{} selected", cal.selected_dates.len()))
            }
        }
        CalendarSelectionMode::Single => cal.selected.map(|d| d.format_display(&formatter)),
        CalendarSelectionMode::None => Some("ReadOnly".to_owned()),
    };
    let stage = prepare_stage(ctx, id, status.as_deref());

    let cal_rect = calendar_stage_rect(stage);
    ctx.state.sandbox.calendar_stage_rect.set(Some(cal_rect));

    let node = ctx.part(1);
    let disabled = ctx.knob_on(5);
    let mut control = ctx.canvas.control_state(node, disabled, false);
    if disabled {
        control.phase = PointerPhase::Idle;
    }

    let desc = DatePickerDesc::new(cal_rect)
        .with_label(id.module_name())
        .disabled(disabled);
    let mut text_ctx = ctx.canvas.text_ctx(1);
    let output = emit_calendar_view(
        node,
        &desc,
        &ctx.state.sandbox.calendar_view,
        control,
        &mut text_ctx,
    );
    ctx.canvas.widget_output(id, node, &output);
    true
}

/// 渲染 `DateRangePicker`（基于 `CalendarView` Range 模式的真实区间选择舞台）。
fn render_date_range_picker(ctx: &mut DemoCtx<'_, '_>) -> bool {
    let id = WidgetCatalogId::DateRangePicker;
    let mut cal_state = ctx.state.sandbox.date_range_picker.clone();
    let first_day = if ctx.knob(1) > 0.5 { 1 } else { 0 };
    cal_state.set_first_day_of_week(first_day);
    cal_state.is_today_highlighted = ctx.knob_on(2);
    cal_state.allow_blackout_in_range = ctx.knob_on(3);
    if !ctx.knob_on(4) {
        cal_state.blackout_dates.clear();
    }

    let formatter = DateTimeFormatter::from_global();
    let range_text = cal_state
        .range()
        .map(|(a, b)| formatter.format_date_range(a.to_calendar_date(), b.to_calendar_date()))
        .or_else(|| {
            cal_state
                .selected
                .map(|s| format!("Start: {}", s.format_display(&formatter)))
        });
    let stage = prepare_stage(ctx, id, range_text.as_deref());

    let cal_rect = calendar_stage_rect(stage);
    ctx.state.sandbox.date_range_stage_rect.set(Some(cal_rect));

    let node = ctx.part(1);
    let disabled = ctx.knob_on(0);
    let mut control = ctx.canvas.control_state(node, disabled, false);
    if disabled {
        control.phase = PointerPhase::Idle;
    }

    let desc = DatePickerDesc::new(cal_rect)
        .with_label(id.module_name())
        .disabled(disabled);
    let mut text_ctx = ctx.canvas.text_ctx(1);
    let output = emit_calendar_view(node, &desc, &cal_state, control, &mut text_ctx);
    ctx.canvas.widget_output(id, node, &output);
    true
}

/// 渲染 `DatePicker`（三列滚轮式日期选择器）。
fn render_date_picker(ctx: &mut DemoCtx<'_, '_>) -> bool {
    let id = WidgetCatalogId::DatePicker;
    let disabled = ctx.knob_on(0);
    let open = ctx.knob_on(1);
    let column_order = match ctx.knob(2).round() as i32 {
        1 => DatePickerColumnOrder::MonthDayYear,
        2 => DatePickerColumnOrder::YearMonthDay,
        3 => DatePickerColumnOrder::DayMonthYear,
        _ => DatePickerColumnOrder::from_global_format(),
    };
    let month_format = if ctx.knob(3) > 0.5 {
        DatePickerMonthFormat::NumericTwoDigits
    } else {
        DatePickerMonthFormat::FullName
    };
    let day_offset = ctx.knob(4).round() as i32;

    let mut wheel = DatePickerWheelState::new(2026, 11, 24).with_open(open);
    if day_offset != 0 {
        wheel.advance(WheelColumn::Day, day_offset);
    }

    let formatted = wheel.format_global();
    let stage = prepare_stage(ctx, id, Some(&formatted));

    let trigger_w = stage.size.x.clamp(240.0, 300.0);
    let trigger_x = stage.origin.x + ((stage.size.x - trigger_w) * 0.5).max(0.0);
    let total_h = if open {
        DATE_PICKER_WHEEL_TRIGGER_HEIGHT + DATE_PICKER_WHEEL_PANEL_HEIGHT
    } else {
        DATE_PICKER_WHEEL_TRIGGER_HEIGHT
    };
    let trigger_y = stage.origin.y + ((stage.size.y - total_h) * 0.5).max(8.0);
    let trigger_rect = Rect::new(
        trigger_x,
        trigger_y,
        trigger_w,
        DATE_PICKER_WHEEL_TRIGGER_HEIGHT,
    );

    let desc = DatePickerWheelDesc::new(trigger_rect)
        .with_label("DatePicker")
        .disabled(disabled)
        .with_column_order(column_order)
        .with_month_format(month_format);

    let mut glyphs = Vec::new();
    for column in desc.column_order.columns() {
        let col_r = desc.trigger_column_rect(column);
        let text = match column {
            WheelColumn::Month => desc.month_format.format_month(wheel.month),
            WheelColumn::Day => format!("{:02}", wheel.day),
            WheelColumn::Year => wheel.year.to_string(),
        };
        let (quads, _) = ctx
            .canvas
            .layout_text(&text, col_r, 13.0, AlignX::Center, AlignY::Center);
        glyphs.extend(quads);
    }

    if wheel.open {
        let row_h = DATE_PICKER_WHEEL_ROW_HEIGHT;
        for column in desc.column_order.columns() {
            let column_rect = desc.column_rect(column);
            for row in 0..DATE_PICKER_WHEEL_ROWS {
                let value = wheel.selected(column) + row as i32 - 2;
                let text = match column {
                    WheelColumn::Month => {
                        let m = u8::try_from((value - 1).rem_euclid(12) + 1).unwrap_or(1);
                        desc.month_format.format_month(m)
                    }
                    WheelColumn::Day => {
                        let days = i32::from(days_in_month(wheel.year, wheel.month)).max(1);
                        let d = (value - 1).rem_euclid(days) + 1;
                        format!("{d:02}")
                    }
                    WheelColumn::Year => value.to_string(),
                };
                let row_rect = Rect::new(
                    column_rect.origin.x,
                    column_rect.origin.y + row as f32 * row_h,
                    column_rect.size.x,
                    row_h,
                );
                let (quads, _) =
                    ctx.canvas
                        .layout_text(&text, row_rect, 12.5, AlignX::Center, AlignY::Center);
                glyphs.extend(quads);
            }
        }
    }

    let node = ctx.part(1);
    let mut control = ctx.canvas.control_state(node, disabled, wheel.open);
    if disabled {
        control.phase = PointerPhase::Idle;
    }

    let output = emit_date_picker_wheel(node, &desc, &wheel, control, &mut glyphs);
    ctx.canvas.widget_output(id, node, &output);
    true
}

/// 渲染 `CalendarDatePicker`（折叠态日期触发器与真实日历浮层）。
fn render_calendar_date_picker(ctx: &mut DemoCtx<'_, '_>) -> bool {
    let id = WidgetCatalogId::CalendarDatePicker;
    let disabled = ctx.knob_on(0);
    let force_open = ctx.knob_on(1);
    let has_date = ctx.knob_on(2);
    let placeholder_idx = (ctx.knob(3).round().max(0.0) as usize) % 3;
    let placeholder = match placeholder_idx {
        1 => "Pick date",
        2 => "Due date",
        _ => "Select a date",
    };
    let radius = ctx.knob(4).clamp(0.0, 16.0);

    // 以沙盒持久化状态为真源（支持点击触发器展开、点击日历选日期与滚轮翻月）；
    // `Open Flyout` 旋钮仅作为同步展开预览开关，不覆盖真实选中的日期与浏览月份。
    let mut picker = ctx.state.sandbox.calendar_date_picker.clone();
    if !has_date {
        picker.set_date(None);
    }
    if force_open && !picker.open {
        picker.expand();
    }
    if disabled {
        picker.collapse();
    }

    let date_label = if picker.date.is_some() {
        picker.selected_text()
    } else {
        "Empty".to_owned()
    };
    let status = if picker.open {
        format!("{date_label} • Open")
    } else {
        date_label
    };
    let stage = prepare_stage(ctx, id, Some(&status));

    // 触发器固定在舞台偏上位置并按浮层宽度居中，确保展开后的 280px 日历浮层
    // 在 420px 舞台内完整显示不被裁剪，且展开/收起时触发器位置保持稳定。
    let ctrl_w = stage.size.x.clamp(180.0, 240.0);
    let panel_w = ctrl_w.max(CALENDAR_DATE_PICKER_PANEL_WIDTH);
    let ctrl_x = stage.origin.x + ((stage.size.x - panel_w) * 0.5).max(0.0);
    let ctrl_y = stage.origin.y + 20.0;
    let ctrl_rect = Rect::new(ctrl_x, ctrl_y, ctrl_w, CALENDAR_DATE_PICKER_HEIGHT);
    ctx.state
        .sandbox
        .calendar_date_picker_stage_rect
        .set(Some(ctrl_rect));

    let desc = CalendarDatePickerDesc::new(ctrl_rect)
        .with_label("CalendarDatePicker")
        .with_placeholder(placeholder)
        .with_radius(radius)
        .disabled(disabled);

    let node = ctx.part(1);
    let mut control = ctx.canvas.control_state(node, disabled, picker.open);
    if disabled {
        control.phase = PointerPhase::Idle;
    }

    let mut text_ctx = ctx.canvas.text_ctx(1);
    let mut output =
        UiWidget::emit_laid_out(&desc, node, ctrl_rect, control, &picker, &mut text_ctx);
    // 将浮层内的日历命中热区同步到 sub_hits，确保点击日历格与翻页箭头可路由回沙盒状态机。
    for overlay in &output.overlays {
        output.sub_hits.extend(overlay.hits.iter().cloned());
    }
    output.flatten_overlays_for_preview();
    ctx.canvas.widget_output(id, node, &output);
    true
}

/// 渲染 `TimePicker`（时分秒三列步进选择器）。
fn render_time_picker(ctx: &mut DemoCtx<'_, '_>) -> bool {
    let id = WidgetCatalogId::TimePicker;
    let disabled = ctx.knob_on(0);
    let clock_format = match ctx.knob(1).round() as i32 {
        1 => TimeClockPreference::Hour24,
        2 => TimeClockPreference::Hour12,
        _ => TimeClockPreference::System,
    };
    let seconds_display = match ctx.knob(2).round() as i32 {
        1 => TimeSecondsPreference::Show,
        2 => TimeSecondsPreference::Hide,
        _ => TimeSecondsPreference::System,
    };
    let active_col = (ctx.knob(3).round().max(0.0) as usize) % 3;
    let hour = (ctx.knob(4).round().clamp(0.0, 23.0)) as u8;
    let minute = (ctx.knob(5).round().clamp(0.0, 59.0)) as u8;
    let second = 0_u8;

    let value = TimeValue::new(hour, minute, second);
    let preview_desc = TimePickerDesc::new(Rect::ZERO, value)
        .with_clock_format(clock_format)
        .with_seconds_display(seconds_display);
    let status = preview_desc.display_value();
    let [display_hour, display_minute, display_third] = preview_desc.column_labels();
    let stage = prepare_stage(ctx, id, Some(&status));

    let ctrl_w = stage.size.x.clamp(200.0, 240.0);
    let ctrl_h = 40.0_f32.min(stage.size.y);
    let ctrl_x = stage.origin.x + ((stage.size.x - ctrl_w) * 0.5).max(0.0);
    let ctrl_y = stage.origin.y + ((stage.size.y - ctrl_h) * 0.5).max(0.0);
    let ctrl_rect = Rect::new(ctrl_x, ctrl_y, ctrl_w, ctrl_h);

    let desc = TimePickerDesc {
        active_column: active_col,
        ..TimePickerDesc::new(ctrl_rect, value)
            .with_clock_format(clock_format)
            .with_seconds_display(seconds_display)
    };

    let gap = 6.0;
    let pad = 4.0;
    let col_w = ((ctrl_rect.width() - pad * 2.0 - gap * 2.0) / 3.0).max(16.0);
    let col_h = (ctrl_rect.height() - pad * 2.0).max(16.0);
    let mut glyphs = Vec::new();
    for (col, val) in [&display_hour, &display_minute, &display_third]
        .iter()
        .enumerate()
    {
        let col_rect = Rect::new(
            ctrl_rect.origin.x + pad + col as f32 * (col_w + gap),
            ctrl_rect.origin.y + pad,
            col_w,
            col_h,
        );
        let (quads, _) =
            ctx.canvas
                .layout_text(val, col_rect, 13.0, AlignX::Center, AlignY::Center);
        glyphs.extend(quads);
    }

    let node = ctx.part(1);
    let mut control = ctx.canvas.control_state(node, disabled, false);
    if disabled {
        control.phase = PointerPhase::Idle;
    }

    let output = emit_time_picker(node, &desc, control, &glyphs);
    ctx.canvas.widget_output(id, node, &output);
    true
}

/// 渲染 `AnalogClock`（模拟表盘时钟）。
fn render_analog_clock(ctx: &mut DemoCtx<'_, '_>) -> bool {
    let id = WidgetCatalogId::AnalogClock;
    let disabled = ctx.knob_on(0);
    let show_digital = ctx.knob_on(1);
    let hour = (ctx.knob(2).round().clamp(0.0, 23.0)) as u8;
    let minute = (ctx.knob(3).round().clamp(0.0, 59.0)) as u8;
    let second = (ctx.knob(4).round().clamp(0.0, 59.0)) as u8;

    let label_time = DateTimeFormatter::from_global().format_time(
        WallTime {
            hour,
            minute,
            second,
        },
        SecondsOverride::FollowPreference,
    );
    let stage = prepare_stage(ctx, id, Some(&label_time));

    let side = stage.size.x.min(stage.size.y).clamp(120.0, 180.0);
    let clock_x = stage.origin.x + ((stage.size.x - side) * 0.5).max(0.0);
    let clock_y = stage.origin.y + ((stage.size.y - side) * 0.5).max(0.0);
    let clock_rect = Rect::new(clock_x, clock_y, side, side);

    let mut desc = AnalogClockDesc::new(clock_rect, hour, minute, second);
    if !show_digital {
        desc = desc.with_digital_label("");
    }

    let node = ctx.part(1);
    let mut control = ctx.canvas.control_state(node, disabled, false);
    if disabled {
        control.phase = PointerPhase::Idle;
    }

    let output = emit_analog_clock_with_shaper(node, &desc, control, |text, origin, size| {
        ctx.canvas.shape(text, origin, size)
    });
    ctx.canvas.widget_output(id, node, &output);
    true
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    match id {
        WidgetCatalogId::CalendarView => render_calendar_view(ctx),
        WidgetCatalogId::DateRangePicker => render_date_range_picker(ctx),
        WidgetCatalogId::DatePicker => render_date_picker(ctx),
        WidgetCatalogId::CalendarDatePicker => render_calendar_date_picker(ctx),
        WidgetCatalogId::TimePicker => render_time_picker(ctx),
        WidgetCatalogId::AnalogClock => render_analog_clock(ctx),
        _ => false,
    }
}
