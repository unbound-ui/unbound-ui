//! 基础输入：按钮、选择控件、滑块与文本输入框。
//! lang-allow: bilingual showcase page copy; Chinese is the zh-CN half

use crate::demo_i18n::DemoLocaleExt as _;
use accesskit::Role;
use unbound_math::{Rect, Vec2};
use unbound_widgets::WidgetCatalogId;
use unbound_widgets::progress::{ProgressDesc, emit_progress};

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};
use crate::widgets::{self, ButtonVariant, Icon};

pub const BUTTONS_INFO: PageInfo = PageInfo {
    title: "Buttons",
    short: "Buttons",
    description: "Four visual weights with normal, hover, pressed, focused and disabled states. Press feedback is a real router hit, not a screenshot.",
    crates: &["unbound-input", "unbound-abi"],
    keywords: "button primary secondary subtle icon four states hover pressed focus disabled",
};

pub const TOGGLES_INFO: PageInfo = PageInfo {
    title: "Toggle & selection",
    short: "Selection",
    description: "Switch, checkbox, radio group and segmented pill. Every control shares the same stable identity and semantics model.",
    crates: &["unbound-input", "unbound-a11y"],
    keywords: "toggle switch checkbox radio segmented selection control",
};

pub const SLIDERS_INFO: PageInfo = PageInfo {
    title: "Sliders & progress",
    short: "Sliders",
    description: "Continuous values with pointer capture, plus determinate and indeterminate progress driven by the animation clock.",
    crates: &["unbound-input", "unbound-anim"],
    keywords: "slider range progress bar indeterminate drag pointer",
};

pub const TEXT_INFO: PageInfo = PageInfo {
    title: "Text field",
    short: "Text field",
    description: "A focused text surface with caret blinking, drag selection and an IME candidate strip. Typing is handled by the shell's key reducer.",
    crates: &["unbound-text", "unbound-input"],
    keywords: "text field input caret selection ime keyboard shaping",
};

pub const BUTTON_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Button variants",
        "Primary, secondary, subtle and icon buttons share one hit-test identity scheme. Click the stage button — the counter proves the event round-trip.",
        &["unbound-input", "unbound-abi"],
        r#"Button::new("Primary")
    .variant(Variant::Primary)
    .on_click(Message::Increment)
    .disabled(state.locked)"#,
        "Four buttons expose their label as the accessible name; disabled buttons are removed from the tab order.",
        &[
            KnobSpec::segmented("Variant", &["Primary", "Secondary", "Subtle", "Icon"], 0),
            KnobSpec::toggle("Disabled", false),
            KnobSpec::check("Focus ring", false),
        ],
        DemoKind::Buttons { icons: false },
    )
    .with_height(250.0),
    ExampleDef::new(
        "Icon buttons",
        "The icon vocabulary used by the title bar and navigation. Icons are painted geometrically, so they inherit the theme and pixel grid.",
        &["unbound-vector", "unbound-input"],
        r#"IconButton::new(Icon::Search)
    .size(40.0)
    .selected(index == active)
    .on_click(Message::SelectIcon(index))"#,
        "Eight toggle buttons; the selected icon is exposed through `aria-pressed`.",
        &[
            KnobSpec::slider("Size", 28.0, 56.0, 2.0, 38.0, "px"),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Buttons { icons: true },
    )
    .with_height(220.0),
];

pub const TOGGLE_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Switch, check and radio",
        "Three selection models with the same focus behavior. Radio buttons participate in a group; the switch and checkbox are independent.",
        &["unbound-input", "unbound-a11y"],
        r#"ToggleSwitch { checked: true, on_change: Message::ToggleA }
CheckBox { checked: false, label: "Notify on completion" }
RadioGroup { selected: 0, options: ["Automatic", "Manual"] }"#,
        "A switch, a checkbox and a three-way radio group; arrow keys move radio selection.",
        &[
            KnobSpec::toggle("Disabled", false),
            KnobSpec::segmented("Density", &["Comfortable", "Compact"], 0),
        ],
        DemoKind::Selection { segmented: false },
    )
    .with_height(270.0),
    ExampleDef::new(
        "Segmented control",
        "A single-choice pill with a sliding selection surface. The same primitive is used for the title bar's zoom and theme switches.",
        &["unbound-input", "unbound-anim"],
        r#"SegmentedControl::new(["Day", "Week", "Month"])
    .selected(state.pill)
    .on_change(Message::SetRange)"#,
        "A three-option tab list; selection follows click and keyboard activation.",
        &[
            KnobSpec::segmented("Options", &["3", "4", "5"], 0),
            KnobSpec::toggle("Full width", true),
        ],
        DemoKind::Selection { segmented: true },
    )
    .with_height(220.0),
];

pub const SLIDER_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Continuous sliders",
        "Drag anywhere on the track; pointer capture keeps the thumb under the cursor even when it leaves the row.",
        &["unbound-input", "unbound-input/src/router.rs"],
        r#"Slider::new("Volume", 0.0, 1.0)
    .value(state.volume)
    .on_input(Message::SetVolume)"#,
        "Three labelled sliders; each exposes its current value and min/max range.",
        &[KnobSpec::toggle("Show ticks", true)],
        DemoKind::Sliders { progress: false },
    )
    .with_height(240.0),
    ExampleDef::new(
        "Progress",
        "Determinate progress reflects a bound value; indeterminate progress is paced by the animation clock. Both the bar and the ring come from the real progress emitter.",
        &["unbound-widgets", "unbound-anim"],
        r#"let desc = ProgressDesc::new(track).value(0.64);
let output = emit_progress(&desc, &state.progress_bar);
canvas.widget_output(WidgetCatalogId::ProgressBar, node, &output);"#,
        "A progress indicator exposes `value` and `max`; the paused state is announced.",
        &[
            KnobSpec::segmented("Mode", &["Determinate", "Indeterminate"], 0),
            KnobSpec::toggle("Pause", false),
        ],
        DemoKind::Sliders { progress: true },
    )
    .with_height(220.0),
];

pub const TEXT_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Focused text field",
        "Click the field and type. The shell routes characters into a real buffer; the caret blinks on the animation clock.",
        &["unbound-text", "unbound-input"],
        r#"TextField::new("Project name")
    .value(&mut state.text)
    .focused(true)
    .on_input(Message::TextChanged)"#,
        "A focused text input; the caret is exposed as a text selection, not a separate element.",
        &[
            KnobSpec::toggle("Read only", false),
            KnobSpec::check("Show IME", true),
        ],
        DemoKind::TextField { selection: false },
    )
    .with_height(240.0),
    ExampleDef::new(
        "Selection & IME",
        "A word selection with a real highlight rect, plus the candidate strip an IME would place under the caret.",
        &["unbound-text/src/selection.rs", "unbound-text/src/shaping.rs"],
        r#"selection = Selection::word_at(caret);
scene.rect(selection.bounds(), 0.0, Token::SELECTION_FILL, 0, 0.0, 0.0);"#,
        "The selected range is exposed through the text input's `selection` property.",
        &[
            KnobSpec::segmented("Selection", &["Word", "Line", "None"], 0),
            KnobSpec::toggle("Read only", false),
        ],
        DemoKind::TextField { selection: true },
    )
    .with_height(240.0),
    ExampleDef::new(
        "Pinyin & Shuangpin live filter sandbox",
        "Full 20,992 CJK ideographs + polyphones with Full Pinyin, 6 Shuangpin schemes (Xiaohe default), and Full/Shuangpin initials. Switch schemes or preset queries live.",
        &["unbound-text/src/pinyin.rs"],
        r#"let matcher = PinyinMatcher::with_scheme(ShuangpinScheme::Xiaohe);
if let Some(hit) = matcher.match_text(item, query) {
    highlight_ranges(item, &hit.char_ranges);
}"#,
        "A live filter sandbox highlighting matched character ranges across Chinese terms.",
        &[
            KnobSpec::segmented(
                "Scheme",
                &["Xiaohe", "Natural", "Microsoft", "Sogou", "Ziguang", "SmartABC"],
                0,
            ),
            KnobSpec::segmented(
                "Query",
                &["voseqi", "cdviqq", "vsqgx", "chongming", "cmwl"],
                0,
            ),
        ],
        DemoKind::PinyinSandbox,
    )
    .with_height(268.0),
];

fn button_variant(index: usize) -> ButtonVariant {
    match index {
        1 => ButtonVariant::Secondary,
        2 => ButtonVariant::Subtle,
        3 => ButtonVariant::Icon,
        _ => ButtonVariant::Primary,
    }
}

/// 按钮展厅。`icons` 选择图标网格变体。
pub fn buttons(ctx: &mut DemoCtx<'_, '_>, icons: bool) {
    if icons {
        icon_buttons(ctx);
        return;
    }
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let variant = button_variant(ctx.knob(0) as usize);
    let disabled = ctx.knob_on(1);
    let show_focus = ctx.knob_on(2);
    let main = Rect::new(
        rect.origin.x + 24.0,
        rect.origin.y + 24.0,
        (rect.size.x * 0.44).clamp(150.0, 260.0),
        44.0,
    );
    let visual = widgets::button(
        ctx.canvas,
        ctx.part(1),
        main,
        match variant {
            ButtonVariant::Primary => ctx.state.locale.demo_pick("Primary action", "主操作按钮"),
            ButtonVariant::Secondary => ctx.state.locale.demo_pick("Secondary", "次要按钮"),
            ButtonVariant::Subtle => ctx.state.locale.demo_pick("Subtle action", "轻量操作"),
            ButtonVariant::Icon => "+",
            ButtonVariant::OnHero => ctx.state.locale.demo_pick("On hero", "横幅主按钮"),
            ButtonVariant::OnHeroSecondary => ctx
                .state
                .locale
                .demo_pick("On hero, secondary", "横幅次按钮"),
        },
        variant,
        !disabled,
    );
    if show_focus {
        ctx.canvas
            .stroke(main.inflate(2.0), 10.0, palette.focus_ring, 2.0);
    }
    let locale = ctx.state.locale;
    let label = match visual {
        crate::canvas::Visual::Hover => locale.demo_pick("hover", "悬停"),
        crate::canvas::Visual::Pressed => locale.demo_pick("pressed", "按压"),
        crate::canvas::Visual::Disabled => locale.demo_pick("disabled", "禁用"),
        crate::canvas::Visual::Idle => locale.demo_pick("normal", "常规"),
    };
    ctx.canvas.text(
        &format!("{}: {label}", locale.demo_pick("state", "状态")),
        Rect::new(main.origin.x, main.max().y + 8.0, main.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
    ctx.canvas.text(
        &if locale.is_zh() {
            format!("已点击 {} 次", ctx.state.demo.clicks)
        } else {
            format!("{} click(s)", ctx.state.demo.clicks)
        },
        Rect::new(main.origin.x, main.max().y + 28.0, main.size.x, 20.0),
        12.0,
        palette.primary,
        AlignX::Start,
        AlignY::Top,
    );

    let row_y = rect.origin.y + 92.0;
    for (index, (label, variant)) in [
        (locale.demo_pick("Primary", "主要"), ButtonVariant::Primary),
        (
            locale.demo_pick("Secondary", "次要"),
            ButtonVariant::Secondary,
        ),
        (locale.demo_pick("Subtle", "轻量"), ButtonVariant::Subtle),
    ]
    .iter()
    .enumerate()
    {
        let btn = Rect::new(
            rect.origin.x + 24.0 + index as f32 * 118.0,
            row_y,
            108.0,
            34.0,
        );
        widgets::button(
            ctx.canvas,
            ctx.part(10 + index as u16),
            btn,
            label,
            *variant,
            !disabled,
        );
    }
    ctx.canvas.text(
        locale.demo_pick(
            "Click any button to exercise the router → reducer → rebuild loop.",
            "点击任意按钮以验证 路由器 → 归约器 → 场景重建 完整闭环。",
        ),
        Rect::new(
            rect.origin.x + 24.0,
            rect.max().y - 30.0,
            rect.size.x - 48.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn icon_buttons(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let size = ctx.knob(0);
    let disabled = ctx.knob_on(1);
    let icons = [
        Icon::Menu,
        Icon::Search,
        Icon::Sun,
        Icon::Moon,
        Icon::Grid,
        Icon::Chart,
        Icon::Snap,
        Icon::Layers,
    ];
    let gap = 10.0;
    for (index, icon) in icons.iter().enumerate() {
        let col = index % 4;
        let row = index / 4;
        let cell = Rect::new(
            rect.origin.x + 12.0 + col as f32 * (size + gap),
            rect.origin.y + 18.0 + row as f32 * (size + gap),
            size,
            size,
        );
        let selected = ctx.state.demo.selected_icon == index;
        let visual = ctx.canvas.visual(ctx.part(10 + index as u16), disabled);
        ctx.canvas.rect(
            cell,
            8.0,
            if selected {
                palette.primary_soft
            } else if visual.is_hovered() {
                palette.control_hover
            } else {
                palette.card_bg
            },
            if selected { 0 } else { palette.card_border },
            1.0,
            0.0,
        );
        widgets::icon(
            ctx.canvas,
            *icon,
            cell,
            if disabled {
                palette.text_muted
            } else if selected {
                palette.primary
            } else {
                palette.text
            },
            palette.card_bg,
        );
        if !disabled {
            ctx.control(
                10 + index as u16,
                cell,
                Role::Button,
                &format!("{} {index}", ctx.state.locale.demo_pick("Icon", "图标")),
                selected,
            );
        }
    }
    ctx.canvas.text(
        ctx.state.locale.demo_pick(
            "Geometric icons · 2 px optical grid",
            "纯图元几何图标 · 2 px 光学网格",
        ),
        Rect::new(
            rect.origin.x + 12.0,
            rect.max().y - 22.0,
            rect.size.x - 24.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

/// 选择控件。
pub fn selection(ctx: &mut DemoCtx<'_, '_>, segmented: bool) {
    if segmented {
        segmented_page(ctx);
        return;
    }
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let disabled = ctx.knob_on(0);
    let compact = ctx.knob(1) > 0.5;
    let row_h = if compact { 30.0 } else { 38.0 };
    let left = Rect::new(
        rect.origin.x + 18.0,
        rect.origin.y + 12.0,
        rect.size.x * 0.52 - 26.0,
        rect.size.y - 24.0,
    );

    let switch = Rect::new(left.origin.x, left.origin.y, left.size.x, row_h);
    widgets::toggle_switch(
        ctx.canvas,
        ctx.part(1),
        switch,
        "Wi-Fi",
        ctx.state.demo.toggle_a,
        disabled,
    );
    let locale = ctx.state.locale;
    let check = Rect::new(left.origin.x, left.origin.y + row_h, left.size.x, row_h);
    widgets::checkbox(
        ctx.canvas,
        ctx.part(2),
        check,
        locale.demo_pick("Notify on completion", "完成后发送通知"),
        ctx.state.demo.toggle_b,
        disabled,
    );
    for (index, label) in [
        locale.demo_pick("Automatic", "自动"),
        locale.demo_pick("Ask me", "每次询问"),
        locale.demo_pick("Never", "从不"),
    ]
    .iter()
    .enumerate()
    {
        let row = Rect::new(
            left.origin.x,
            left.origin.y + row_h * 2.0 + row_h * index as f32,
            left.size.x,
            row_h,
        );
        widgets::radio(
            ctx.canvas,
            ctx.part(10 + index as u16),
            row,
            label,
            ctx.state.demo.radio_choice == index,
            disabled,
        );
    }
    if disabled {
        ctx.canvas.text(
            locale.demo_pick(
                "disabled: pointer events suppressed",
                "已禁用：指针事件已屏蔽",
            ),
            Rect::new(left.origin.x, left.max().y - 18.0, left.size.x, 14.0),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Top,
        );
    }

    let panel = Rect::new(
        rect.origin.x + rect.size.x * 0.55,
        rect.origin.y + 16.0,
        rect.size.x * 0.45 - 18.0,
        rect.size.y - 32.0,
    );
    ctx.canvas
        .rect(panel, 8.0, palette.stage_bg, palette.card_border, 1.0, 0.0);
    ctx.canvas.text(
        locale.demo_pick("Selection group", "分段选择组"),
        Rect::new(
            panel.origin.x + 14.0,
            panel.origin.y + 10.0,
            panel.size.x - 28.0,
            18.0,
        ),
        12.0,
        palette.text,
        AlignX::Start,
        AlignY::Top,
    );
    let pills = [
        locale.demo_pick("Day", "按日"),
        locale.demo_pick("Week", "按周"),
        locale.demo_pick("Month", "按月"),
    ];
    let pill_rect = Rect::new(
        panel.origin.x + 14.0,
        panel.origin.y + 36.0,
        panel.size.x - 28.0,
        32.0,
    );
    let ids = [ctx.part(20), ctx.part(21), ctx.part(22)];
    widgets::segmented(
        ctx.canvas,
        &ids,
        pill_rect,
        &pills,
        ctx.state.demo.pill_choice.min(2),
        disabled,
        // 胶囊会滑动到新槽位，而不是瞬移（`A-04`）。
        Some(ctx.state.demo.pill_spring.value),
    );
    ctx.canvas.text(
        &format!(
            "{}: {}",
            locale.demo_pick("selected", "当前选中"),
            pills[ctx.state.demo.pill_choice.min(2)]
        ),
        Rect::new(
            panel.origin.x + 14.0,
            pill_rect.max().y + 10.0,
            panel.size.x - 28.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
}

fn segmented_page(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let count = match ctx.knob(0) as usize {
        1 => 4,
        2 => 5,
        _ => 3,
    };
    let full_width = ctx.knob_on(1);
    let locale = ctx.state.locale;
    let all_options = [
        locale.demo_pick("Day", "日"),
        locale.demo_pick("Week", "周"),
        locale.demo_pick("Month", "月"),
        locale.demo_pick("Quarter", "季"),
        locale.demo_pick("Year", "年"),
    ];
    let labels = &all_options[..count];
    let ids: Vec<u64> = (0..count as u16)
        .map(|index| ctx.part(30 + index))
        .collect();
    let width = if full_width {
        rect.size.x - 48.0
    } else {
        (count as f32 * 86.0).min(rect.size.x - 48.0)
    };
    let pill = Rect::new(rect.origin.x + 24.0, rect.origin.y + 28.0, width, 38.0);
    widgets::segmented(
        ctx.canvas,
        &ids,
        pill,
        labels,
        ctx.state.demo.pill_choice.min(count - 1),
        false,
        Some(ctx.state.demo.pill_spring.value),
    );
    ctx.canvas.text(
        &if locale.is_zh() {
            format!("SegmentedControl · {count} 个选项")
        } else {
            format!("SegmentedControl · {count} options")
        },
        Rect::new(pill.origin.x, pill.max().y + 14.0, pill.size.x, 18.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
    let indicator = Rect::new(
        pill.origin.x
            + pill.size.x / count as f32 * ctx.state.demo.pill_choice.min(count - 1) as f32
            + 6.0,
        pill.max().y + 44.0,
        pill.size.x / count as f32 - 12.0,
        4.0,
    );
    ctx.canvas
        .rect(indicator, 2.0, palette.primary, 0, 0.0, 0.0);
    ctx.canvas.text(
        locale.demo_pick(
            "selection indicator animates with unbound-anim",
            "选中指示胶囊由 unbound-anim 物理弹簧驱动",
        ),
        Rect::new(pill.origin.x, indicator.max().y + 6.0, pill.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
}

/// 滑块与进度条。
pub fn sliders(ctx: &mut DemoCtx<'_, '_>, progress: bool) {
    if progress {
        progress_bar(ctx);
        return;
    }
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let ticks = ctx.knob_on(0);
    let locale = ctx.state.locale;
    let labels = [
        locale.demo_pick("Volume", "音量"),
        locale.demo_pick("Brightness", "亮度"),
        locale.demo_pick("Playback speed", "播放倍速"),
    ];
    for (index, label) in labels.iter().enumerate() {
        let row_y = rect.origin.y + 18.0 + index as f32 * 58.0;
        ctx.canvas.text(
            label,
            Rect::new(rect.origin.x + 18.0, row_y, rect.size.x - 120.0, 16.0),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Top,
        );
        ctx.canvas.text(
            &format!("{:.0} %", ctx.state.demo.sliders[index] * 100.0),
            Rect::new(rect.max().x - 92.0, row_y, 74.0, 16.0),
            12.0,
            palette.text_muted,
            AlignX::End,
            AlignY::Top,
        );
        let track = Rect::new(rect.origin.x + 18.0, row_y + 26.0, rect.size.x - 36.0, 18.0);
        let node = ctx.part(1 + index as u16);
        widgets::slider(
            ctx.canvas,
            node,
            track,
            ctx.state.demo.sliders[index],
            0.0,
            1.0,
        );
        ctx.canvas.range(node, track, 0.0, 1.0, 0.01);
        if ticks {
            for tick in 0..=4 {
                let x = track.origin.x + track.size.x * tick as f32 / 4.0;
                ctx.canvas.rect(
                    Rect::new(x - 1.0, track.max().y + 2.0, 2.0, 4.0),
                    0.0,
                    palette.stage_grid,
                    0,
                    0.0,
                    0.0,
                );
            }
        }
    }
    ctx.canvas.text(
        locale.demo_pick(
            "Pointer capture keeps the thumb tracking after it leaves the row.",
            "指针捕获确保光标离开轨道行后滑块依然精准跟随。",
        ),
        Rect::new(
            rect.origin.x + 18.0,
            rect.max().y - 24.0,
            rect.size.x - 36.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn progress_bar(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let indeterminate = ctx.knob(0) > 0.5;
    let paused = ctx.knob_on(1);
    let value = if paused {
        0.64
    } else {
        (ctx.state.demo.elapsed * 0.18).rem_euclid(1.0)
    };
    let track = Rect::new(
        rect.origin.x + 24.0,
        rect.origin.y + 48.0,
        (rect.size.x - 160.0).max(120.0),
        12.0,
    );
    ctx.canvas.text(
        if indeterminate {
            ctx.state.locale.demo_pick("Indeterminate", "不确定态")
        } else {
            ctx.state.locale.demo_pick("Determinate", "确定态")
        },
        Rect::new(track.origin.x, rect.origin.y + 8.0, 120.0, 20.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    ctx.canvas.text(
        &format!("{:.0} %", value * 100.0),
        Rect::new(track.max().x - 54.0, rect.origin.y + 6.0, 54.0, 20.0),
        12.0,
        palette.text,
        AlignX::End,
        AlignY::Center,
    );

    // 进度条和圆环均由真实的 `emit_progress` 绘制，
    // 并由外壳每帧推进的持久化 `ProgressState` 进行缓动。
    let mut bar = ProgressDesc::new(track).with_label("Upload");
    bar = if indeterminate {
        bar.indeterminate()
    } else {
        bar.value(value)
    };
    let bar_output = emit_progress(&bar, &ctx.state.demo.progress_bar);
    ctx.canvas
        .widget_output(WidgetCatalogId::ProgressBar, ctx.part(1), &bar_output);

    let ring_rect = Rect::new(rect.max().x - 104.0, rect.origin.y + 24.0, 80.0, 80.0);
    let mut ring = ProgressDesc::circular(ring_rect).with_label("Sync");
    ring = if indeterminate {
        ring.indeterminate()
    } else {
        ring.value(value)
    };
    let ring_output = emit_progress(&ring, &ctx.state.demo.progress_ring);
    ctx.canvas
        .widget_output(WidgetCatalogId::ProgressBar, ctx.part(2), &ring_output);

    let locale = ctx.state.locale;
    ctx.canvas.text(
        if paused {
            locale.demo_pick("paused · progress frozen", "已暂停 · 进度已冻结")
        } else {
            locale.demo_pick("paced by the animation clock", "由动画时钟实时驱动")
        },
        Rect::new(track.origin.x, track.max().y + 16.0, track.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
    ctx.canvas.text(
        locale.demo_pick(
            "bar + ring · analytic SDF arc",
            "进度条 + 进度环 · 共用同一圆角矩形着色器",
        ),
        Rect::new(track.origin.x, track.max().y + 38.0, track.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
}

/// 文本输入框、选区与 IME。
pub fn text_field(ctx: &mut DemoCtx<'_, '_>, selection: bool) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let read_only = ctx.knob_on(if selection { 1 } else { 0 });
    let field = Rect::new(
        rect.origin.x + 20.0,
        if selection {
            rect.origin.y + 18.0
        } else {
            rect.origin.y + 30.0
        },
        rect.size.x - 40.0,
        46.0,
    );
    let focused = ctx.state.demo.text.focused;
    ctx.canvas.rect(
        field,
        8.0,
        palette.card_bg,
        if focused {
            palette.primary
        } else {
            palette.border
        },
        if focused { 2.0 } else { 1.0 },
        if focused { 6.0 } else { 0.0 },
    );
    let text_rect = Rect::new(
        field.origin.x + 14.0,
        field.origin.y,
        field.size.x - 28.0,
        field.size.y,
    );
    let edit = &ctx.state.demo.text.edit;
    let buffer = edit.text();
    let scroll = edit.scroll_x();
    let view_width = (text_rect.size.x - 8.0).max(24.0);
    ctx.state
        .set_editor_view(crate::state::EditorId::Demo, view_width);
    let line = Rect::new(
        text_rect.origin.x + 4.0,
        field.origin.y + 10.0,
        view_width,
        (field.size.y - 20.0).max(8.0),
    );
    if focused {
        if let Some((from, to)) = crate::editor::selection_span(ctx.canvas.labels, edit, 15.0) {
            ctx.canvas.rect(
                Rect::new(
                    line.origin.x + from - scroll,
                    line.origin.y,
                    (to - from).max(1.0),
                    line.size.y,
                ),
                2.0,
                palette.selection_fill,
                0,
                0.0,
                0.0,
            );
        }
    }
    let locale = ctx.state.locale;
    let display = if buffer.is_empty() {
        locale.demo_pick("Project name", "项目名称")
    } else {
        buffer
    };
    let color = if buffer.is_empty() {
        palette.text_muted
    } else {
        palette.text
    };
    ctx.canvas.begin_clip(Rect::new(
        text_rect.origin.x + 4.0,
        field.origin.y,
        view_width,
        field.size.y,
    ));
    let text_width = ctx.canvas.labels.measure(display, 15.0).x.max(view_width);
    let text_rect_used = Rect::new(
        text_rect.origin.x + 4.0 - scroll,
        text_rect.origin.y,
        text_width,
        text_rect.size.y,
    );
    let (quads, _) =
        ctx.canvas
            .layout_text(display, text_rect_used, 15.0, AlignX::Start, AlignY::Center);
    ctx.canvas.glyphs(&quads, color);
    if let Some(underline) =
        crate::editor::preedit_underline(ctx.canvas.labels, edit, 15.0, text_rect_used)
    {
        ctx.canvas
            .rect(underline, 0.0, palette.primary, 0, 0.0, 0.0);
    }
    if focused {
        let caret = text_rect.origin.x + 4.0 - scroll
            + crate::editor::caret_x(ctx.canvas.labels, buffer, edit.cursor(), 15.0);
        if ctx.state.demo.text.caret_visible() {
            ctx.canvas.rect(
                Rect::new(caret, line.origin.y, 1.5, line.size.y),
                0.0,
                palette.primary,
                0,
                0.0,
                0.0,
            );
        }
        ctx.state.set_ime_anchor(Vec2::new(caret, field.max().y));
    }
    ctx.canvas.end_clip();
    ctx.canvas.text(
        locale.demo_pick(
            "Click, then type · Backspace deletes · Esc releases focus",
            "点击即可键入 · Backspace 删除 · Esc 释放焦点",
        ),
        Rect::new(field.origin.x, field.max().y + 8.0, field.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
    if selection {
        let ime = Rect::new(field.origin.x, field.max().y + 34.0, 220.0, 34.0);
        ctx.canvas
            .rect(ime, 8.0, palette.overlay_bg, palette.card_border, 1.0, 6.0);
        ctx.canvas.text(
            "1 Unbound",
            Rect::new(ime.origin.x + 12.0, ime.origin.y, 70.0, ime.size.y),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            "2 UI",
            Rect::new(ime.origin.x + 82.0, ime.origin.y, 70.0, ime.size.y),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            "3 Layout",
            Rect::new(ime.origin.x + 152.0, ime.origin.y, 60.0, ime.size.y),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            locale.demo_pick(
                "IME candidate strip · shaping happens before commit",
                "IME 候选词条 · 提交前即实时塑形渲染",
            ),
            Rect::new(ime.origin.x, ime.max().y + 8.0, rect.size.x - 40.0, 16.0),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Top,
        );
    }
    if read_only {
        ctx.canvas.text(
            locale.demo_pick("Read only", "只读"),
            Rect::new(field.max().x - 78.0, field.origin.y + 12.0, 66.0, 20.0),
            12.0,
            palette.text_muted,
            AlignX::End,
            AlignY::Center,
        );
    }
    if !read_only {
        ctx.control(
            1,
            field,
            Role::TextInput,
            locale.demo_pick("Project name", "项目名称"),
            false,
        );
    }
}

/// 全拼 + 6 套双拼（默认小鹤双拼）+ 全拼/双拼首字母实时检索与高亮区间沙盒。
pub fn pinyin_sandbox(ctx: &mut DemoCtx<'_, '_>) {
    use unbound_text::{PinyinMatcher, ShuangpinScheme, set_global_shuangpin_scheme};

    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let scheme_idx = (ctx.knob(0).round().max(0.0) as usize).min(ShuangpinScheme::ALL.len() - 1);
    let preset_idx = (ctx.knob(1).round().max(0.0) as usize).min(4);
    let scheme = ShuangpinScheme::from_index(scheme_idx);
    set_global_shuangpin_scheme(scheme);

    let preset_queries = ["voseqi", "cdviqq", "vsqgx", "chongming", "cmwl"];
    let query = preset_queries[preset_idx];
    let matcher = PinyinMatcher::with_scheme(scheme);

    let bar = Rect::new(
        rect.origin.x + 20.0,
        rect.origin.y + 12.0,
        rect.size.x - 40.0,
        36.0,
    );
    ctx.canvas
        .rect(bar, 8.0, palette.card_bg, palette.primary, 1.5, 4.0);
    let locale = ctx.state.locale;
    ctx.canvas.text(
        &if locale.is_zh() {
            format!("检索词：\"{query}\"   ·   双拼方案：{}", scheme.label())
        } else {
            format!("Query: \"{query}\"   ·   Scheme: {}", scheme.label())
        },
        Rect::new(
            bar.origin.x + 12.0,
            bar.origin.y,
            bar.size.x - 24.0,
            bar.size.y,
        ),
        12.5,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    let items = [
        "着色器管线", // lang-ok: Pinyin & Shuangpin demo target
        "材质球资产", // lang-ok: Pinyin & Shuangpin demo target
        "重命名文件", // lang-ok: Pinyin & Shuangpin demo target
        "魑魅魍魉",   // lang-ok: Pinyin & Shuangpin demo target
    ];
    for (idx, item) in items.iter().enumerate() {
        let y = bar.max().y + 10.0 + idx as f32 * 40.0;
        let row = Rect::new(bar.origin.x, y, bar.size.x, 34.0);
        let hit = matcher.match_text(item, query);
        let is_hit = hit.is_some();
        ctx.canvas.rect(
            row,
            4.0,
            if is_hit {
                palette.primary_soft
            } else {
                palette.stage_bg
            },
            if is_hit {
                palette.primary
            } else {
                palette.border
            },
            1.0,
            0.0,
        );
        ctx.canvas.text(
            item,
            Rect::new(row.origin.x + 12.0, y, 200.0, row.size.y),
            12.5,
            if is_hit {
                palette.text
            } else {
                palette.text_muted
            },
            AlignX::Start,
            AlignY::Center,
        );
        let sp = scheme.encode_text(item);
        let detail = if let Some(m) = hit {
            format!(
                "HIT · ranges={:?} · score={} · sp={sp}",
                m.char_ranges, m.score
            )
        } else {
            format!("— · sp={sp}")
        };
        ctx.canvas.text(
            &detail,
            Rect::new(row.origin.x + 216.0, y, row.size.x - 228.0, row.size.y),
            12.0,
            if is_hit {
                palette.primary
            } else {
                palette.text_muted
            },
            AlignX::Start,
            AlignY::Center,
        );
    }
}

pub fn shortcut_manager(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let mgr_rect = Rect::new(
        rect.origin.x + 12.0,
        rect.origin.y + 8.0,
        (rect.size.x - 24.0).max(260.0),
        (rect.size.y - 52.0).max(240.0),
    );
    let bar_rect = Rect::new(
        mgr_rect.origin.x,
        mgr_rect.max().y + 8.0,
        mgr_rect.size.x,
        32.0,
    );

    let mut engine = unbound_text::TextEngine::new();
    let mut cache = unbound_text::GlyphCache::new();
    let mut text_ctx = unbound_widgets::TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let desc = unbound_widgets::ShortcutManagerDesc::new(mgr_rect);
    let mgr_out = unbound_widgets::emit_shortcut_manager(
        94_100,
        &desc,
        &ctx.state.demo.shortcut_manager,
        &ctx.state.demo.shortcut_registry,
        &ctx.state.demo.shortcut_overrides,
        unbound_widgets::ControlState::default(),
        &mut text_ctx,
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::ShortcutManager, 94_100, &mgr_out);

    let bar_desc = unbound_widgets::ShortcutBarDesc::from_registry(
        bar_rect,
        &ctx.state.demo.shortcut_registry,
        &ctx.state.demo.shortcut_overrides,
        None,
    );
    let mut bar_quads = Vec::new();
    let mut cursor_x = bar_rect.origin.x + 12.0;
    for entry in bar_desc.entries.iter().take(4) {
        let label = format!("{}: {}", entry.chord, entry.label);
        let q = text_ctx.shape_line(
            &label,
            Rect::new(cursor_x, bar_rect.origin.y, 160.0, bar_rect.height()),
            11.5,
            500,
            unbound_widgets::AlignX::Left,
            unbound_widgets::AlignY::Middle,
        );
        bar_quads.extend(q);
        cursor_x += 170.0;
    }
    let bar_out = unbound_widgets::emit_shortcut_bar(
        94_101,
        &bar_desc,
        unbound_widgets::ControlState::default(),
        &bar_quads,
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::ShortcutBar, 94_101, &bar_out);
}
