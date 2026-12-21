//! `basic_input` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use crate::demo_i18n::DemoLocaleExt as _;
use unbound_icons::FluentIcon;
use unbound_input::KeyDisplayDialect;
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_widgets::badge::{ChipDesc, emit_chip};
use unbound_widgets::button::{
    ButtonDesc, ButtonSize, ButtonVariant, emit_button, emit_button_with_tokens,
};
use unbound_widgets::checkbox::{CheckState, CheckboxDesc, CheckboxTokens, emit_checkbox};
use unbound_widgets::checkbox_with_description::{
    CheckBoxWithDescriptionDesc, emit_checkbox_with_description_with_shaper,
};
use unbound_widgets::color_picker::{
    ColorFormat, ColorPickerDesc, ColorPickerState, Hsva, emit_color_picker,
};
use unbound_widgets::color_picker_button::{
    ColorPickerButtonDesc, emit_color_picker_button_with_shaper,
};
use unbound_widgets::color_swatch::{ColorSwatchDesc, SWATCH_SIZE, emit_color_swatch};
use unbound_widgets::combobox::{
    COMBO_PADDING, COMBO_ROW, ComboItem, ComboboxDesc, ComboboxState, emit_combobox_popup,
    emit_combobox_trigger,
};
use unbound_widgets::drop_down_button::{
    DROP_DOWN_BUTTON_CHEVRON_INSET, DropDownButtonDesc, DropDownButtonState, emit_drop_down_button,
};
use unbound_widgets::eyedropper::{EyedropperDesc, emit_eyedropper_with_shaper};
use unbound_widgets::hyperlink_button::{HyperlinkButtonDesc, emit_hyperlink_button};
use unbound_widgets::radio::{RadioDesc, RadioTokens, emit_radio};
use unbound_widgets::radio_buttons::{RadioButtonsDesc, emit_radio_buttons_with_shaper};
use unbound_widgets::range_selector::{RangeSelectorDesc, emit_range_selector};
use unbound_widgets::rating::{RatingDesc, render_rating_with_text};
use unbound_widgets::repeat_button::{RepeatButtonDesc, RepeatButtonState, emit_repeat_button};
use unbound_widgets::segmented::{SegmentedDesc, emit_segmented_with_shaper};
use unbound_widgets::select::{SelectDesc, SelectState, emit_select_with_glyphs};
use unbound_widgets::shortcut_key_visual::{
    ShortcutKeyVisualDesc, emit_shortcut_key_visual_with_shaper,
};
use unbound_widgets::slider::{SLIDER_LABELED_HEIGHT, SliderDesc, SliderTokens, emit_slider};
use unbound_widgets::split_button::{
    DROPDOWN_WIDTH, SplitButtonDesc, SplitButtonState, emit_split_button_with_glyphs,
};
use unbound_widgets::stepper::{
    StepItem, StepStatus, StepperDesc, StepperOrientation, emit_stepper,
};
use unbound_widgets::swipe_control::{SwipeControlDesc, SwipeSide, emit_swipe_control};
use unbound_widgets::switch::{
    SWITCH_HEADER_LINE, SwitchDesc, SwitchLayout, SwitchTokens, emit_switch,
};
use unbound_widgets::toggle_button::{
    ToggleButtonDesc, ToggleButtonState, emit_toggle_button_with_glyphs,
};
use unbound_widgets::toggle_split_button::{
    ToggleSplitButtonDesc, ToggleSplitButtonState, emit_toggle_split_button,
};
use unbound_widgets::token_view::{TokenViewDesc, emit_token_view_with_shaper};
use unbound_widgets::{PointerPhase, WidgetCatalogId, WidgetIcon, WidgetOutput};

use crate::canvas::{AlignX, AlignY};
use crate::pages::{DemoCtx, KnobSpec};

// ── 27 个 BasicInput 组件专属属性旋钮 ──────────────────────────────────────

const KNOBS_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Variant", &["Primary", "Secondary", "Subtle"], 0),
    KnobSpec::segmented("Size", &["Sm", "Md", "Lg"], 1),
    KnobSpec::toggle("Loading", false),
];

const KNOBS_TOGGLE_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Checked", false),
];

const KNOBS_SPLIT_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Variant", &["Secondary", "Primary"], 0),
    KnobSpec::toggle("Menu Open", false),
];

const KNOBS_TOGGLE_SPLIT_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Checked", false),
    KnobSpec::toggle("Menu Open", false),
];

const KNOBS_DROP_DOWN_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Open", false),
];

const KNOBS_HYPERLINK_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("With URI", true),
];

const KNOBS_REPEAT_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Simulate Held", false),
    KnobSpec::slider("Interval", 50.0, 400.0, 50.0, 100.0, "ms"),
];

const KNOBS_CHECKBOX: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("CheckState", &["Unchecked", "Checked", "Indeterminate"], 1),
];

const KNOBS_CHECKBOX_WITH_DESC: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Checked", true),
];

const KNOBS_RADIO_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Selected", &["Comfortable", "Compact", "Dense"], 0),
];

const KNOBS_RADIO_BUTTONS: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Selected", &["Option A", "Option B", "Option C"], 0),
];

const KNOBS_TOGGLE_SWITCH: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("On", true),
    KnobSpec::segmented("Layout", &["Row", "Header"], 0),
];

const KNOBS_SEGMENTED: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Selected", &["Day", "Week", "Month"], 0),
    KnobSpec::toggle("Disable Last", false),
];

const KNOBS_CHIP: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Selected", false),
    KnobSpec::toggle("Closable", true),
];

const KNOBS_SLIDER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Value", 0.0, 100.0, 5.0, 50.0, "%"),
    KnobSpec::toggle("Show Ticks", false),
    KnobSpec::toggle("Value Tooltip", true),
];

const KNOBS_RANGE_SELECTOR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Low", 0.0, 80.0, 5.0, 20.0, ""),
    KnobSpec::slider("High", 20.0, 100.0, 5.0, 80.0, ""),
];

const KNOBS_RATING_CONTROL: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("ReadOnly", false),
    KnobSpec::toggle("Allow Half", true),
    KnobSpec::slider("Rating", 0.5, 5.0, 0.5, 4.5, "*"),
];

const KNOBS_STEPPER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Active Step", &["Plan", "Build", "Ship"], 1),
    KnobSpec::segmented("Orientation", &["Horizontal", "Vertical"], 0),
];

const KNOBS_COLOR_PICKER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Hue", 0.0, 360.0, 15.0, 210.0, "deg"),
    KnobSpec::segmented("Format", &["Hex", "Rgba", "Oklch"], 0),
];

const KNOBS_COLOR_SWATCH: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Selected", false),
    KnobSpec::slider("Swatch", 0.0, 9.0, 1.0, 0.0, ""),
];

const KNOBS_COLOR_PICKER_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Color", &["#0078D4", "#107C10", "#D83B01", "#8764B8"], 0),
    KnobSpec::toggle("Show Label", true),
];

const KNOBS_EYEDROPPER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Sample", &["#0078D4", "#E74856", "#00CC6A", "#FFB900"], 0),
];

const KNOBS_COMBO_BOX: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Selected", &["None", "Apple", "Banana", "Cherry"], 1),
    KnobSpec::toggle("Disable Last", false),
];

const KNOBS_COMBO_BOX_EDITABLE: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented(
        "Preset",
        &["Segoe UI Variable", "Cascadia Mono", "Consolas"],
        0,
    ),
    KnobSpec::toggle("Show Popup", true),
];

const KNOBS_SWIPE_CONTROL: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Side", &["Closed", "Left", "Right"], 1),
];

const KNOBS_TOKEN_VIEW: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Removable", true),
    KnobSpec::segmented("Selected", &["None", "Rust", "WinUI", "GPU"], 1),
];

const KNOBS_SHORTCUT_KEY_VISUAL: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Preset", &["Win+Shift+T", "Ctrl+K", "Alt+Enter"], 0),
    KnobSpec::segmented("Dialect", &["Windows", "macOS"], 0),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::Button => Some(KNOBS_BUTTON),
        WidgetCatalogId::ToggleButton => Some(KNOBS_TOGGLE_BUTTON),
        WidgetCatalogId::SplitButton => Some(KNOBS_SPLIT_BUTTON),
        WidgetCatalogId::ToggleSplitButton => Some(KNOBS_TOGGLE_SPLIT_BUTTON),
        WidgetCatalogId::DropDownButton => Some(KNOBS_DROP_DOWN_BUTTON),
        WidgetCatalogId::HyperlinkButton => Some(KNOBS_HYPERLINK_BUTTON),
        WidgetCatalogId::RepeatButton => Some(KNOBS_REPEAT_BUTTON),
        WidgetCatalogId::CheckBox => Some(KNOBS_CHECKBOX),
        WidgetCatalogId::CheckBoxWithDescription => Some(KNOBS_CHECKBOX_WITH_DESC),
        WidgetCatalogId::RadioButton => Some(KNOBS_RADIO_BUTTON),
        WidgetCatalogId::RadioButtons => Some(KNOBS_RADIO_BUTTONS),
        WidgetCatalogId::ToggleSwitch => Some(KNOBS_TOGGLE_SWITCH),
        WidgetCatalogId::Segmented => Some(KNOBS_SEGMENTED),
        WidgetCatalogId::Chip => Some(KNOBS_CHIP),
        WidgetCatalogId::Slider => Some(KNOBS_SLIDER),
        WidgetCatalogId::RangeSelector => Some(KNOBS_RANGE_SELECTOR),
        WidgetCatalogId::RatingControl => Some(KNOBS_RATING_CONTROL),
        WidgetCatalogId::Stepper => Some(KNOBS_STEPPER),
        WidgetCatalogId::ColorPicker => Some(KNOBS_COLOR_PICKER),
        WidgetCatalogId::ColorSwatch => Some(KNOBS_COLOR_SWATCH),
        WidgetCatalogId::ColorPickerButton => Some(KNOBS_COLOR_PICKER_BUTTON),
        WidgetCatalogId::Eyedropper => Some(KNOBS_EYEDROPPER),
        WidgetCatalogId::ComboBox => Some(KNOBS_COMBO_BOX),
        WidgetCatalogId::ComboBoxEditable => Some(KNOBS_COMBO_BOX_EDITABLE),
        WidgetCatalogId::SwipeControl => Some(KNOBS_SWIPE_CONTROL),
        WidgetCatalogId::TokenView => Some(KNOBS_TOKEN_VIEW),
        WidgetCatalogId::ShortcutKeyVisual => Some(KNOBS_SHORTCUT_KEY_VISUAL),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::Button => Some(
            "let desc = ButtonDesc::new(rect, \"Save Changes\")\n\
             \x20   .with_variant(ButtonVariant::Primary)\n\
             \x20   .with_size(ButtonSize::Md)\n\
             \x20   .with_loading(false);\n\
             let out = emit_button(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::ToggleButton => Some(
            "let desc = ToggleButtonDesc::new(rect, \"Pin Panel\", checked);\n\
             let tb_state = ToggleButtonState::new(checked);\n\
             let out = emit_toggle_button_with_glyphs(node, &desc, &tb_state, state, &glyphs);",
        ),
        WidgetCatalogId::SplitButton => Some(
            "let desc = SplitButtonDesc::new(rect, \"Run Build\")\n\
             \x20   .variant(ButtonVariant::Secondary);\n\
             let sb_state = SplitButtonState::new();\n\
             let out = emit_split_button_with_glyphs(node, &desc, &sb_state, state, &glyphs);",
        ),
        WidgetCatalogId::ToggleSplitButton => Some(
            "let desc = ToggleSplitButtonDesc::new(rect, \"Bold\");\n\
             let tsb_state = ToggleSplitButtonState { checked, menu_open };\n\
             let out = emit_toggle_split_button(node, &desc, &tsb_state, state, &mut glyphs);",
        ),
        WidgetCatalogId::DropDownButton => Some(
            "let desc = DropDownButtonDesc::new(rect, \"Options\");\n\
             let dd_state = DropDownButtonState { open };\n\
             let out = emit_drop_down_button(node, &desc, &dd_state, state, &mut glyphs);",
        ),
        WidgetCatalogId::HyperlinkButton => Some(
            "let desc = HyperlinkButtonDesc::new(rect, \"Documentation\")\n\
             \x20   .with_uri(\"https://unbound.ui/docs\");\n\
             let out = emit_hyperlink_button(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::RepeatButton => Some(
            "let desc = RepeatButtonDesc::new(rect, \"Hold to Repeat\")\n\
             \x20   .with_timing(400, 100);\n\
             let out = emit_repeat_button(node, &desc, &repeat_state, state, &mut glyphs);",
        ),
        WidgetCatalogId::CheckBox => Some(
            "let desc = CheckboxDesc::new(rect, \"Snap to grid\")\n\
             \x20   .with_state(CheckState::Checked);\n\
             let out = emit_checkbox(node, &desc, state, &[], &glyphs, CheckboxTokens::standard());",
        ),
        WidgetCatalogId::CheckBoxWithDescription => Some(
            "let desc = CheckBoxWithDescriptionDesc::new(rect, \"Auto Save\", \"Save changes automatically on focus loss\")\n\
             \x20   .with_checked(true);\n\
             let out = emit_checkbox_with_description_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::RadioButton => Some(
            "let desc = RadioDesc::new(rect, \"Comfortable\").with_selected(true);\n\
             let out = emit_radio(node, &desc, state, &glyphs, RadioTokens::standard());",
        ),
        WidgetCatalogId::RadioButtons => Some(
            "let desc = RadioButtonsDesc::new(rect, \"Options\", items)\n\
             \x20   .with_selected_index(selected);\n\
             let out = emit_radio_buttons_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::ToggleSwitch => Some(
            "let desc = SwitchDesc::new(rect, \"Hardware Acceleration\")\n\
             \x20   .with_on(is_on)\n\
             \x20   .with_layout(SwitchLayout::Row);\n\
             let out = emit_switch(node, &desc, state, &glyphs, SwitchTokens::standard());",
        ),
        WidgetCatalogId::Segmented => Some(
            "let desc = SegmentedDesc::new(rect, &[\"Day\", \"Week\", \"Month\"])\n\
             \x20   .with_selected(selected);\n\
             let out = emit_segmented_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::Chip => Some(
            "let desc = ChipDesc::new(rect, \"Filter\").selected().closable();\n\
             let out = emit_chip(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::Slider => Some(
            "let desc = SliderDesc::new(rect, \"Opacity\", value, 0.0, 100.0)\n\
             \x20   .with_step(5.0)\n\
             \x20   .with_ticks(true)\n\
             \x20   .with_value_tooltip(true);\n\
             let out = emit_slider(node, &desc, state, &glyphs, SliderTokens::standard());",
        ),
        WidgetCatalogId::RangeSelector => Some(
            "let desc = RangeSelectorDesc::new(rect, 0.0, 100.0)\n\
             \x20   .with_range(low, high);\n\
             let out = emit_range_selector(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::RatingControl => Some(
            "let desc = RatingDesc { rect, value: 4.5, allow_half: true, read_only: false, ..RatingDesc::new(rect, 4.5) };\n\
             let out = render_rating_with_text(node, &desc, state, &mut text_ctx);",
        ),
        WidgetCatalogId::Stepper => Some(
            "let desc = StepperDesc::new(rect, steps)\n\
             \x20   .with_orientation(StepperOrientation::Horizontal);\n\
             let out = emit_stepper(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::ColorPicker => Some(
            "let mut desc = ColorPickerDesc::new(rect);\n\
             desc.format = ColorFormat::Hex;\n\
             let picker = ColorPickerState::new(Hsva::new(hue, 0.85, 0.90, 1.0).to_color());\n\
             let out = emit_color_picker(node, &desc, &picker, state, &mut glyphs);",
        ),
        WidgetCatalogId::ColorSwatch => Some(
            "let desc = ColorSwatchDesc::new(rect, Token::accent_swatch(idx), \"Accent swatch\")\n\
             \x20   .selected(selected);\n\
             let out = emit_color_swatch(node, &desc, state);",
        ),
        WidgetCatalogId::ColorPickerButton => Some(
            "let desc = ColorPickerButtonDesc::new(rect, \"#0078D4\")\n\
             \x20   .with_label(\"#0078D4\");\n\
             let out = emit_color_picker_button_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::Eyedropper => Some(
            "let desc = EyedropperDesc::new(rect, \"#0078D4\");\n\
             let out = emit_eyedropper_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::ComboBox => Some(
            "let desc = SelectDesc::new(rect, options).with_placeholder(\"Choose fruit...\");\n\
             let mut select_state = SelectState::new();\n\
             select_state.selected = Some(0);\n\
             let out = emit_select_with_glyphs(node, &desc, &select_state, state, &glyphs);",
        ),
        WidgetCatalogId::ComboBoxEditable => Some(
            "let desc = ComboboxDesc::new(rect, items);\n\
             let mut combo = ComboboxState::new(&desc);\n\
             combo.set_query(&desc, \"Segoe UI Variable\");\n\
             combo.set_open(true);\n\
             let out = emit_combobox_trigger(node, &desc, &combo, state, &mut trig_glyphs);",
        ),
        WidgetCatalogId::SwipeControl => Some(
            "let desc = SwipeControlDesc::new(rect)\n\
             \x20   .with_left(\"Delete\")\n\
             \x20   .with_right(\"Archive\")\n\
             \x20   .side(SwipeSide::Left);\n\
             let out = emit_swipe_control(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::TokenView => Some(
            "let desc = TokenViewDesc::new(rect, tokens)\n\
             \x20   .with_selected_index(Some(0))\n\
             \x20   .with_removable(true);\n\
             let out = emit_token_view_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::ShortcutKeyVisual => Some(
            "let desc = ShortcutKeyVisualDesc::new_with_dialect(rect, keys, KeyDisplayDialect::Windows);\n\
             let out = emit_shortcut_key_visual_with_shaper(node, &desc, state, shaper);",
        ),
        _ => None,
    }
}

/// 在给定矩形中居中塑形文本。
fn shape_centered(ctx: &mut DemoCtx<'_, '_>, text: &str, rect: Rect, size: f32) -> Vec<GlyphQuad> {
    ctx.canvas
        .layout_text(text, rect, size, AlignX::Center, AlignY::Center)
        .0
}

/// 在给定矩形中左对齐并垂直居中塑形文本。
fn shape_centered_y(
    ctx: &mut DemoCtx<'_, '_>,
    text: &str,
    rect: Rect,
    x: f32,
    size: f32,
) -> Vec<GlyphQuad> {
    let box_rect = Rect::new(
        x,
        rect.origin.y,
        (rect.max().x - x).max(1.0),
        rect.size.y.max(1.0),
    );
    ctx.canvas
        .layout_text(text, box_rect, size, AlignX::Start, AlignY::Center)
        .0
}

/// 在给定矩形中右对齐并垂直居中塑形文本。
fn shape_right_y(ctx: &mut DemoCtx<'_, '_>, text: &str, rect: Rect, size: f32) -> Vec<GlyphQuad> {
    ctx.canvas
        .layout_text(text, rect, size, AlignX::End, AlignY::Center)
        .0
}

/// 合并子控件输出到主输出，保留子命中区域、无障碍节点与浮层。
fn merge_child(dst: &mut WidgetOutput, child_node: u64, mut src: WidgetOutput) {
    if let Some(mut hit) = src.hit.take() {
        hit.node = child_node;
        dst.sub_hits.push(hit);
    }
    if let Some(a11y) = src.a11y.take() {
        dst.sub_a11y.push((child_node, a11y));
    }
    dst.overlays.extend(src.overlays.drain(..));
    dst.append_child_primitives(src);
}

/// 将离散旋钮浮点值安全转换为索引。
fn knob_index(ctx: &DemoCtx<'_, '_>, idx: usize) -> usize {
    ctx.knob(idx).round().max(0.0) as usize
}

/// 读取沙盒内由真实点击写入的选中索引（未点击过时返回 `None`，避免盲目叠加旋钮索引）。
fn sandbox_selected_opt(ctx: &DemoCtx<'_, '_>, id: WidgetCatalogId) -> Option<usize> {
    ctx.state.sandbox.selected_indices.get(&(id as u8)).copied()
}

/// 构造点击触发类按钮的顶部标题文本（按需附加点击计数与附加状态）。
fn click_title(
    ctx: &DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    clicks: u32,
    suffix: Option<&str>,
) -> String {
    let mut parts = vec![id.module_name().to_owned()];
    if clicks > 0 {
        parts.push(format!(
            "{clicks} {}",
            ctx.state.locale.demo_pick("clicks", "次点击")
        ));
    }
    if let Some(extra) = suffix {
        if !extra.is_empty() {
            parts.push(extra.to_owned());
        }
    }
    parts.join(" • ")
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    if knobs_for(id).is_none() {
        return false;
    }

    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let clicks = ctx.state.sandbox.get_clicks(id);

    let pad_x = 24.0_f32;
    let stage = Rect::new(
        rect.origin.x + pad_x,
        rect.origin.y + 42.0,
        (rect.size.x - pad_x * 2.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);

    let node = ctx.part(1);
    let disabled = ctx.knob_on(0);
    let sandbox_toggle = ctx.state.sandbox.get_toggle(id);
    let mut state = ctx.canvas.control_state(node, disabled, sandbox_toggle);
    if disabled {
        state.phase = PointerPhase::Idle;
    }

    let o = stage.origin;

    let title_text = match id {
        WidgetCatalogId::Button => {
            let variant = match knob_index(ctx, 1) % 3 {
                0 => ButtonVariant::Primary,
                1 => ButtonVariant::Secondary,
                _ => ButtonVariant::Subtle,
            };
            let size = match knob_index(ctx, 2) % 3 {
                0 => ButtonSize::Sm,
                1 => ButtonSize::Md,
                _ => ButtonSize::Lg,
            };
            let loading = ctx.knob_on(3);

            let btn_w = (stage.size.x * 0.50).clamp(112.0, 168.0).min(stage.size.x);
            let btn_h = stage.size.y.min(size.height());
            let btn_r = Rect::new(o.x, o.y, btn_w, btn_h);
            let loading_phase = if loading {
                (ctx.state.demo.elapsed * unbound_widgets::spinner::SPINNER_ROTATIONS_PER_SEC)
                    .rem_euclid(1.0)
            } else {
                0.0
            };
            let desc = ButtonDesc::new(btn_r, "Save Changes")
                .with_variant(variant)
                .with_size(size)
                .with_loading(loading)
                .with_loading_phase(loading_phase);
            let mut glyphs = shape_centered(ctx, "Save Changes", btn_r, 13.0);
            let mut out = emit_button(node, &desc, state, &mut glyphs);

            // 右侧并排展示带图标的次要按钮，覆盖 `emit_button_with_tokens` 用法。
            let avail_w = (stage.size.x - btn_w - 12.0).max(0.0);
            if avail_w >= 80.0 {
                let btn2_w = avail_w.min(136.0);
                let btn2_r = Rect::new(btn_r.max().x + 12.0, o.y, btn2_w, btn_h);
                let node2 = ctx.part(2);
                let state2 = ctx.canvas.control_state(node2, disabled, false);
                let desc2 = ButtonDesc::new(btn2_r, "Apply")
                    .with_variant(ButtonVariant::Secondary)
                    .with_size(size)
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Check));
                let mut glyphs2 = shape_centered(ctx, "Apply", btn2_r, 13.0);
                let out2 =
                    emit_button_with_tokens(node2, &desc2, state2, desc2.tokens(), &mut glyphs2);
                merge_child(&mut out, node2, out2);
            }
            ctx.canvas.widget_output(id, node, &out);

            click_title(
                ctx,
                id,
                clicks,
                loading.then_some(ctx.state.locale.demo_pick("Loading", "加载中")),
            )
        }

        WidgetCatalogId::ToggleButton => {
            let checked = ctx.knob_on(1) ^ sandbox_toggle;
            let tb_r = Rect::new(o.x, o.y, stage.size.x.min(168.0), stage.size.y.min(36.0));
            let label = if checked { "Pinned" } else { "Pin Panel" };
            let desc = ToggleButtonDesc::new(tb_r, label, checked).disabled(disabled);
            let tb_state = ToggleButtonState::new(checked);
            let glyphs = shape_centered(ctx, label, tb_r, 13.0);
            let tb_ctrl = ctx.canvas.control_state(node, disabled, checked);
            let out = emit_toggle_button_with_glyphs(node, &desc, &tb_state, tb_ctrl, &glyphs);
            ctx.canvas.widget_output(id, node, &out);

            format!(
                "{} • {}",
                id.module_name(),
                if checked {
                    ctx.state.locale.demo_pick("Checked", "已选中")
                } else {
                    ctx.state.locale.demo_pick("Unchecked", "未选中")
                }
            )
        }

        WidgetCatalogId::SplitButton => {
            let variant = if knob_index(ctx, 1) % 2 == 1 {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            };
            let menu_open = ctx.knob_on(2);
            let sb_r = Rect::new(o.x, o.y, stage.size.x.min(184.0), stage.size.y.min(36.0));
            let desc = SplitButtonDesc::new(sb_r, "Run Build")
                .variant(variant)
                .disabled(disabled);
            let sb_state = SplitButtonState {
                menu_open,
                main_pressed: state.phase == PointerPhase::Pressed,
                arrow_pressed: false,
            };
            let main_r = Rect::new(
                sb_r.origin.x,
                sb_r.origin.y,
                (sb_r.width() - DROPDOWN_WIDTH).max(0.0),
                sb_r.height(),
            );
            let glyphs = shape_centered(ctx, "Run Build", main_r, 13.0);
            let out = emit_split_button_with_glyphs(node, &desc, &sb_state, state, &glyphs);
            ctx.canvas.widget_output(id, node, &out);

            click_title(
                ctx,
                id,
                clicks,
                menu_open.then_some(ctx.state.locale.demo_pick("Menu Open", "菜单已展开")),
            )
        }

        WidgetCatalogId::ToggleSplitButton => {
            let checked = ctx.knob_on(1) ^ sandbox_toggle;
            let menu_open = ctx.knob_on(2);
            let ts_r = Rect::new(o.x, o.y, stage.size.x.min(184.0), stage.size.y.min(36.0));
            let desc = ToggleSplitButtonDesc::new(ts_r, "Bold").disabled(disabled);
            let tsb_state = ToggleSplitButtonState { checked, menu_open };
            let mut glyphs = shape_centered(ctx, "Bold", desc.main_rect(), 13.0);
            let tsb_ctrl = ctx.canvas.control_state(node, disabled, checked);
            let out = emit_toggle_split_button(node, &desc, &tsb_state, tsb_ctrl, &mut glyphs);
            ctx.canvas.widget_output(id, node, &out);

            let state_label = if checked {
                ctx.state.locale.demo_pick("Checked", "已选中")
            } else {
                ctx.state.locale.demo_pick("Unchecked", "未选中")
            };
            if menu_open {
                format!(
                    "{} • {} • {}",
                    id.module_name(),
                    state_label,
                    ctx.state.locale.demo_pick("Menu Open", "菜单已展开")
                )
            } else {
                format!("{} • {}", id.module_name(), state_label)
            }
        }

        WidgetCatalogId::DropDownButton => {
            let open = ctx.knob_on(1);
            let dd_r = Rect::new(o.x, o.y, stage.size.x.min(180.0), stage.size.y.min(34.0));
            let desc = DropDownButtonDesc::new(dd_r, "Options").disabled(disabled);
            let dd_state = DropDownButtonState { open };
            // 为右侧固定下拉箭头预留宽度，避免文字与箭头重叠。
            let text_r = Rect::new(
                dd_r.origin.x + 12.0,
                dd_r.origin.y,
                (dd_r.width() - DROP_DOWN_BUTTON_CHEVRON_INSET - 20.0).max(20.0),
                dd_r.height(),
            );
            let mut glyphs = shape_centered_y(ctx, "Options", text_r, text_r.origin.x, 13.0);
            let dd_ctrl = ctx.canvas.control_state(node, disabled, open);
            let out = emit_drop_down_button(node, &desc, &dd_state, dd_ctrl, &mut glyphs);
            ctx.canvas.widget_output(id, node, &out);

            click_title(
                ctx,
                id,
                clicks,
                open.then_some(ctx.state.locale.demo_pick("Open", "已展开")),
            )
        }

        WidgetCatalogId::HyperlinkButton => {
            let with_uri = ctx.knob_on(1);
            let hb_r = Rect::new(o.x, o.y, stage.size.x.min(180.0), stage.size.y.min(32.0));
            let mut desc = HyperlinkButtonDesc::new(hb_r, "Documentation").disabled(disabled);
            if with_uri {
                desc = desc.with_uri("https://unbound.ui/docs");
            }
            let mut glyphs = shape_centered(ctx, "Documentation", hb_r, 13.0);
            let out = emit_hyperlink_button(node, &desc, state, &mut glyphs);
            ctx.canvas.widget_output(id, node, &out);

            click_title(
                ctx,
                id,
                clicks,
                with_uri.then_some("https://unbound.ui/docs"),
            )
        }

        WidgetCatalogId::RepeatButton => {
            let interval_ms = ctx.knob(2).round().clamp(50.0, 400.0) as u32;
            let held = ctx.knob_on(1) || state.phase == PointerPhase::Pressed;
            let rb_r = Rect::new(o.x, o.y, stage.size.x.min(180.0), stage.size.y.min(34.0));
            let desc = RepeatButtonDesc::new(rb_r, "Hold to Repeat")
                .with_timing(400, interval_ms)
                .disabled(disabled);
            let mut repeat = RepeatButtonState::new();
            if held {
                repeat.begin();
                repeat.elapsed_ms = 700;
            }
            let mut glyphs = shape_centered(ctx, "Hold to Repeat", rb_r, 13.0);
            let out = emit_repeat_button(node, &desc, &repeat, state, &mut glyphs);
            ctx.canvas.widget_output(id, node, &out);

            let suffix = if held {
                format!(
                    "{interval_ms}ms • {}",
                    ctx.state.locale.demo_pick("Held", "长按中")
                )
            } else {
                format!("{interval_ms}ms")
            };
            click_title(ctx, id, clicks, Some(&suffix))
        }

        WidgetCatalogId::CheckBox => {
            // 点击在未选/已选间自然切换；三态由旋钮显式指定，点击半选态转为已选。
            let check_state = match (knob_index(ctx, 1) % 3, sandbox_toggle) {
                (0, false) | (1, true) => CheckState::Unchecked,
                (1, false) | (0, true) | (2, true) => CheckState::Checked,
                _ => CheckState::Indeterminate,
            };
            let ctrl_r = Rect::new(o.x, o.y, stage.size.x.min(220.0), stage.size.y.min(32.0));
            let desc = CheckboxDesc::new(ctrl_r, "Snap to grid").with_state(check_state);
            let label_r = desc.label_rect();
            let glyphs = shape_centered_y(ctx, "Snap to grid", label_r, label_r.origin.x, 13.0);
            let cb_ctrl =
                ctx.canvas
                    .control_state(node, disabled, check_state == CheckState::Checked);
            let out = emit_checkbox(
                node,
                &desc,
                cb_ctrl,
                &[],
                &glyphs,
                CheckboxTokens::standard(),
            );
            ctx.canvas.widget_output(id, node, &out);

            let state_label = match check_state {
                CheckState::Unchecked => ctx.state.locale.demo_pick("Unchecked", "未勾选"),
                CheckState::Checked => ctx.state.locale.demo_pick("Checked", "已勾选"),
                CheckState::Indeterminate => ctx.state.locale.demo_pick("Indeterminate", "半选"),
            };
            format!("{} • {}", id.module_name(), state_label)
        }

        WidgetCatalogId::CheckBoxWithDescription => {
            let checked = ctx.knob_on(1) ^ sandbox_toggle;
            let cb_r = Rect::new(o.x, o.y, stage.size.x.min(340.0), stage.size.y.min(64.0));
            let desc = CheckBoxWithDescriptionDesc::new(
                cb_r,
                "Auto Save",
                "Save changes automatically on focus loss",
            )
            .with_checked(checked);
            let cb_ctrl = ctx.canvas.control_state(node, disabled, checked);
            let out =
                emit_checkbox_with_description_with_shaper(node, &desc, cb_ctrl, |t, p, s| {
                    ctx.canvas.shape(t, p, s)
                });
            ctx.canvas.widget_output(id, node, &out);

            format!(
                "{} • {}",
                id.module_name(),
                if checked {
                    ctx.state.locale.demo_pick("Checked", "已勾选")
                } else {
                    ctx.state.locale.demo_pick("Unchecked", "未勾选")
                }
            )
        }

        WidgetCatalogId::RadioButton => {
            let labels = ["Comfortable", "Compact", "Dense"];
            let sel =
                sandbox_selected_opt(ctx, id).unwrap_or_else(|| knob_index(ctx, 1)) % labels.len();
            let item_w = (stage.size.x / 3.0).clamp(96.0, 140.0);
            let row_h = stage.size.y.min(32.0);
            let mut out = WidgetOutput::default();
            for (idx, &lbl) in labels.iter().enumerate() {
                let item_r = Rect::new(o.x + idx as f32 * item_w, o.y, item_w - 8.0, row_h);
                let item_node = ctx.part(10 + idx as u16);
                let item_state = ctx.canvas.control_state(item_node, disabled, idx == sel);
                let r_desc = RadioDesc::new(item_r, lbl).with_selected(idx == sel);
                let label_r = r_desc.label_rect();
                let glyphs = shape_centered_y(ctx, lbl, label_r, label_r.origin.x, 12.5);
                let item_out = emit_radio(
                    item_node,
                    &r_desc,
                    item_state,
                    &glyphs,
                    RadioTokens::standard(),
                );
                if idx == 0 {
                    out = item_out;
                } else {
                    merge_child(&mut out, item_node, item_out);
                }
            }
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {}", id.module_name(), labels[sel])
        }

        WidgetCatalogId::RadioButtons => {
            let labels = ["Option A", "Option B", "Option C"];
            let sel =
                sandbox_selected_opt(ctx, id).unwrap_or_else(|| knob_index(ctx, 1)) % labels.len();
            let rb_r = Rect::new(o.x, o.y, stage.size.x.min(260.0), stage.size.y.min(144.0));
            let desc = RadioButtonsDesc::new(
                rb_r,
                "Options",
                labels.iter().map(|&s| s.to_owned()).collect(),
            )
            .with_selected_index(sel);
            let out = emit_radio_buttons_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            });
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {}", id.module_name(), labels[sel])
        }

        WidgetCatalogId::ToggleSwitch => {
            let is_on = ctx.knob_on(1) ^ sandbox_toggle;
            let layout = if knob_index(ctx, 2) % 2 == 1 {
                SwitchLayout::Header
            } else {
                SwitchLayout::Row
            };
            let sw_h = match layout {
                SwitchLayout::Row => stage.size.y.min(32.0),
                SwitchLayout::Header => stage.size.y.min(56.0),
            };
            let sw_r = Rect::new(o.x, o.y, stage.size.x.min(260.0), sw_h);
            let desc = SwitchDesc::new(sw_r, "Hardware Acceleration")
                .with_on(is_on)
                .with_layout(layout);
            // Row 排版文字与轨道同行居左；Header 排版文字独占顶部标题行，避免覆盖下方轨道。
            let label_r = match layout {
                SwitchLayout::Row => Rect::new(
                    sw_r.origin.x,
                    sw_r.origin.y,
                    (sw_r.size.x - desc.track_rect().size.x - 12.0).max(40.0),
                    sw_r.size.y,
                ),
                SwitchLayout::Header => Rect::new(
                    sw_r.origin.x,
                    sw_r.origin.y,
                    sw_r.size.x,
                    SWITCH_HEADER_LINE,
                ),
            };
            let glyphs = shape_centered_y(
                ctx,
                "Hardware Acceleration",
                label_r,
                label_r.origin.x,
                13.0,
            );
            let sw_ctrl = ctx.canvas.control_state(node, disabled, is_on);
            let out = emit_switch(node, &desc, sw_ctrl, &glyphs, SwitchTokens::standard());
            ctx.canvas.widget_output(id, node, &out);

            format!(
                "{} • {}",
                id.module_name(),
                if is_on {
                    ctx.state.locale.demo_pick("On", "开启")
                } else {
                    ctx.state.locale.demo_pick("Off", "关闭")
                }
            )
        }

        WidgetCatalogId::Segmented => {
            let labels = ["Day", "Week", "Month"];
            let disable_last = ctx.knob_on(2);
            let raw_sel =
                sandbox_selected_opt(ctx, id).unwrap_or_else(|| knob_index(ctx, 1)) % labels.len();
            let sel = if disable_last && raw_sel == 2 {
                1
            } else {
                raw_sel
            };
            let seg_r = Rect::new(o.x, o.y, stage.size.x.min(280.0), stage.size.y.min(34.0));
            let desc = SegmentedDesc::new(seg_r, &labels)
                .with_selected(sel)
                .with_disabled(2, disable_last);
            let out =
                emit_segmented_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s));
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {}", id.module_name(), labels[sel])
        }

        WidgetCatalogId::Chip => {
            let selected = ctx.knob_on(1);
            let closable = ctx.knob_on(2);
            let chip_r = Rect::new(o.x, o.y, if closable { 112.0 } else { 88.0 }, 30.0);
            let mut desc = ChipDesc::new(chip_r, "Filter").disabled(disabled);
            if selected {
                desc = desc.selected();
            }
            if closable {
                desc = desc.closable();
            }
            let glyphs = shape_centered_y(ctx, "Filter", chip_r, chip_r.origin.x + 14.0, 12.5);
            let chip_ctrl = ctx.canvas.control_state(node, disabled, selected);
            let out = emit_chip(node, &desc, chip_ctrl, &glyphs);
            ctx.canvas.widget_output(id, node, &out);

            format!(
                "{} • {}",
                id.module_name(),
                if selected {
                    ctx.state.locale.demo_pick("Selected", "已选中")
                } else {
                    ctx.state.locale.demo_pick("Unselected", "未选中")
                }
            )
        }

        WidgetCatalogId::Slider => {
            let val = ctx
                .state
                .sandbox
                .slider_values
                .get(&(id as u8))
                .copied()
                .unwrap_or_else(|| ctx.knob(1));
            // 启用双区防重叠布局所需的 44px 高度，标签居顶部 20px 区域，轨道与刻度居下方。
            let ctrl_r = Rect::new(
                o.x,
                o.y,
                stage.size.x.min(320.0),
                stage.size.y.min(SLIDER_LABELED_HEIGHT),
            );
            let desc = SliderDesc::new(ctrl_r, "Opacity", val, 0.0, 100.0)
                .with_step(5.0)
                .with_ticks(ctx.knob_on(2))
                .with_value_tooltip(ctx.knob_on(3));
            let text = format!("Opacity: {val:.0}%");
            let glyphs = ctx.canvas.shape(
                &text,
                Vec2::new(ctrl_r.origin.x, ctrl_r.origin.y + 2.0),
                12.0,
            );
            let out = emit_slider(node, &desc, state, &glyphs, SliderTokens::standard());
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {val:.0}%", id.module_name())
        }

        WidgetCatalogId::RangeSelector => {
            let low = ctx.knob(1);
            let high = ctx.knob(2);
            let rs_r = Rect::new(o.x, o.y, stage.size.x.min(280.0), 36.0);
            let desc = RangeSelectorDesc::new(rs_r, 0.0, 100.0)
                .with_range(low, high)
                .disabled(disabled);
            let range_text = format!("{:.0} - {:.0}", desc.low, desc.high);
            let mut glyphs = shape_centered(
                ctx,
                &range_text,
                Rect::new(rs_r.origin.x, rs_r.max().y + 4.0, rs_r.width(), 16.0),
                11.5,
            );
            let out = emit_range_selector(node, &desc, state, &mut glyphs);
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {range_text}", id.module_name())
        }

        WidgetCatalogId::RatingControl => {
            let rating_r = Rect::new(o.x, o.y, stage.size.x.min(200.0), stage.size.y.min(36.0));
            let read_only = ctx.knob_on(1);
            let allow_half = ctx.knob_on(2);
            let knob_rating = ctx.knob(3);
            let raw_value = if !read_only && (ctx.state.sandbox.rating_value - 4.5).abs() > 0.01 {
                ctx.state.sandbox.rating_value
            } else {
                knob_rating
            };
            let value = if allow_half {
                raw_value
            } else {
                raw_value.round().clamp(1.0, 5.0)
            };
            let desc = RatingDesc {
                rect: rating_r,
                value,
                allow_half,
                read_only,
                label: "Rating".to_owned(),
                z: 600,
            };
            let mut text_ctx = ctx.canvas.text_ctx(1);
            let out = render_rating_with_text(node, &desc, state, &mut text_ctx);
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {value:.1} / 5", id.module_name())
        }

        WidgetCatalogId::Stepper => {
            let step_names = ["Plan", "Build", "Ship"];
            let active_step = sandbox_selected_opt(ctx, id).unwrap_or_else(|| knob_index(ctx, 1))
                % step_names.len();
            let orientation = if knob_index(ctx, 2) % 2 == 1 {
                StepperOrientation::Vertical
            } else {
                StepperOrientation::Horizontal
            };
            let stp_r = match orientation {
                StepperOrientation::Horizontal => {
                    Rect::new(o.x, o.y, stage.size.x.min(360.0), 40.0)
                }
                StepperOrientation::Vertical => {
                    Rect::new(o.x, o.y, stage.size.x.min(240.0), stage.size.y.min(132.0))
                }
            };
            let status_for = |idx: usize| {
                if idx < active_step {
                    StepStatus::Completed
                } else if idx == active_step {
                    StepStatus::Active
                } else {
                    StepStatus::Pending
                }
            };
            let desc = StepperDesc::new(
                stp_r,
                vec![
                    StepItem::new("Plan", status_for(0)),
                    StepItem::new("Build", status_for(1)),
                    StepItem::new("Ship", status_for(2)),
                ],
            )
            .with_orientation(orientation);

            let labels = ["1 Plan", "2 Build", "3 Ship"];
            let mut glyphs = Vec::new();
            match orientation {
                StepperOrientation::Horizontal => {
                    // 水平模式圆点分布在左/中/右端，标签置于轨道下方对齐对应圆点，避免压住圆点。
                    let lbl_y = stp_r.max().y + 6.0;
                    let slot_w = (stp_r.width() / 3.0).max(40.0);
                    let left_r = Rect::new(stp_r.origin.x, lbl_y, slot_w, 18.0);
                    let mid_r = Rect::new(stp_r.origin.x + slot_w, lbl_y, slot_w, 18.0);
                    let right_r = Rect::new(stp_r.max().x - slot_w, lbl_y, slot_w, 18.0);
                    glyphs.extend(shape_centered_y(
                        ctx,
                        labels[0],
                        left_r,
                        left_r.origin.x,
                        11.5,
                    ));
                    glyphs.extend(shape_centered(ctx, labels[1], mid_r, 11.5));
                    glyphs.extend(shape_right_y(ctx, labels[2], right_r, 11.5));
                }
                StepperOrientation::Vertical => {
                    let pad_y = 8.0_f32.min((stp_r.height() * 0.1).max(0.0));
                    let badge_sz = 22.0_f32.min(((stp_r.height() - pad_y * 2.0) / 3.0).max(4.0));
                    let span = (stp_r.height() - badge_sz - pad_y * 2.0).max(0.0);
                    for (idx, lbl) in labels.iter().enumerate() {
                        let cy =
                            stp_r.origin.y + pad_y + badge_sz * 0.5 + span * (idx as f32 * 0.5);
                        let lbl_r = Rect::new(
                            stp_r.origin.x + 48.0,
                            cy - 10.0,
                            (stp_r.width() - 56.0).max(40.0),
                            20.0,
                        );
                        glyphs.extend(shape_centered_y(ctx, lbl, lbl_r, lbl_r.origin.x, 11.5));
                    }
                }
            }
            let out = emit_stepper(node, &desc, state, &glyphs);
            ctx.canvas.widget_output(id, node, &out);

            format!(
                "{} • {}/3 {}",
                id.module_name(),
                active_step + 1,
                step_names[active_step]
            )
        }

        WidgetCatalogId::ColorPicker => {
            let hue = ctx
                .state
                .sandbox
                .slider_values
                .get(&(id as u8))
                .map_or_else(|| ctx.knob(1), |v| v * 3.6);
            let format = match knob_index(ctx, 2) % 3 {
                0 => ColorFormat::Hex,
                1 => ColorFormat::Rgba,
                _ => ColorFormat::Oklch,
            };
            let cp_rect = Rect::new(o.x, o.y, stage.size.x.min(340.0), stage.size.y);
            let mut desc = ColorPickerDesc::new(cp_rect);
            desc.disabled = disabled;
            desc.format = format;
            let hsva = Hsva::new(hue, 0.85, 0.90, 1.0);
            let picker = ColorPickerState::new(hsva.to_color());
            let readout = format.format(hsva);
            let layout = desc.layout();
            let text_pos = match layout.swatches.last() {
                Some(last) => Vec2::new(last.max().x + 12.0, last.origin.y + 3.0),
                None => Vec2::new(o.x + 12.0, o.y + cp_rect.size.y - 24.0),
            };
            let mut glyphs = ctx.canvas.shape(&readout, text_pos, 11.5);
            let out = emit_color_picker(node, &desc, &picker, state, &mut glyphs);
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {readout}", id.module_name())
        }

        WidgetCatalogId::ColorSwatch => {
            let idx = knob_index(ctx, 2) % 10;
            let selected = ctx.knob_on(1);
            let swatch_r = Rect::new(o.x, o.y, SWATCH_SIZE, SWATCH_SIZE);
            let desc = ColorSwatchDesc::new(swatch_r, Token::accent_swatch(idx), "Accent swatch")
                .selected(selected);
            let sw_ctrl = ctx.canvas.control_state(node, disabled, selected);
            let out = emit_color_swatch(node, &desc, sw_ctrl);
            ctx.canvas.widget_output(id, node, &out);

            if selected {
                format!(
                    "{} • Swatch #{idx} • {}",
                    id.module_name(),
                    ctx.state.locale.demo_pick("Selected", "已选中")
                )
            } else {
                format!("{} • Swatch #{idx}", id.module_name())
            }
        }

        WidgetCatalogId::ColorPickerButton => {
            let palette_hex = ["#0078D4", "#107C10", "#D83B01", "#8764B8"];
            let color_idx = ctx
                .state
                .sandbox
                .selected_indices
                .get(&(id as u8))
                .copied()
                .unwrap_or_else(|| knob_index(ctx, 1))
                % palette_hex.len();
            let hex = palette_hex[color_idx];
            let palette_open = ctx.state.sandbox.get_toggle(id);
            let show_label = ctx.knob_on(2);
            let cpb_r = Rect::new(
                o.x,
                o.y,
                if show_label { 132.0 } else { 64.0 },
                stage.size.y.min(34.0),
            );
            let mut desc = ColorPickerButtonDesc::new(cpb_r, hex);
            if show_label {
                desc = desc.with_label(hex);
            }
            let out = emit_color_picker_button_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            });
            ctx.canvas.widget_output(id, node, &out);

            if palette_open && cpb_r.max().y + 8.0 + SWATCH_SIZE <= stage.max().y {
                for (sw_idx, &sw_hex) in palette_hex.iter().enumerate() {
                    let sw_r = Rect::new(
                        o.x + sw_idx as f32 * (SWATCH_SIZE + 8.0),
                        cpb_r.max().y + 8.0,
                        SWATCH_SIZE,
                        SWATCH_SIZE,
                    );
                    let sw_node = ctx.part(10 + sw_idx as u16);
                    let sw_desc = ColorSwatchDesc::new(sw_r, Token::accent_swatch(sw_idx), sw_hex)
                        .selected(sw_idx == color_idx);
                    let sw_ctrl = ctx
                        .canvas
                        .control_state(sw_node, disabled, sw_idx == color_idx);
                    let sw_out = emit_color_swatch(sw_node, &sw_desc, sw_ctrl);
                    ctx.canvas.widget_output(id, sw_node, &sw_out);
                }
            }

            if palette_open {
                format!("{} • {hex} • Palette", id.module_name())
            } else {
                format!("{} • {hex}", id.module_name())
            }
        }

        WidgetCatalogId::Eyedropper => {
            let samples = ["#0078D4", "#E74856", "#00CC6A", "#FFB900"];
            let sample_idx = ctx
                .state
                .sandbox
                .selected_indices
                .get(&(id as u8))
                .copied()
                .unwrap_or_else(|| knob_index(ctx, 1))
                % samples.len();
            let hex = samples[sample_idx];
            let eye_r = Rect::new(o.x, o.y, stage.size.x.min(136.0), stage.size.y.min(124.0));
            let desc = EyedropperDesc::new(eye_r, hex);
            let out = emit_eyedropper_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            });
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {hex}", id.module_name())
        }

        WidgetCatalogId::ComboBox => {
            let options = ["Apple", "Banana", "Cherry"];
            let disable_last = ctx.knob_on(2);
            let ctrl_r = Rect::new(o.x, o.y, stage.size.x.min(220.0), stage.size.y.min(34.0));
            let mut desc = SelectDesc::new(ctrl_r, options.iter().map(|&s| s.to_owned()).collect())
                .with_placeholder("Choose fruit...");
            if disable_last {
                desc = desc.with_disabled_option(2);
            }
            let mut select_state = SelectState::new();
            let k_sel = knob_index(ctx, 1);
            select_state.selected = sandbox_selected_opt(ctx, id)
                .map(|i| i % options.len())
                .or_else(|| (k_sel > 0).then(|| (k_sel - 1) % options.len()));
            let display = desc.display_text(&select_state).to_owned();
            let glyphs = shape_centered_y(ctx, &display, ctrl_r, ctrl_r.origin.x + 12.0, 13.0);
            let out = emit_select_with_glyphs(node, &desc, &select_state, state, &glyphs);
            ctx.canvas.widget_output(id, node, &out);

            let status = select_state
                .selected
                .map_or(ctx.state.locale.demo_pick("None", "未选择"), |i| {
                    options[i]
                });
            format!("{} • {status}", id.module_name())
        }

        WidgetCatalogId::ComboBoxEditable => {
            let labels = ["Segoe UI Variable", "Cascadia Mono", "Consolas"];
            let preset_idx = knob_index(ctx, 1) % labels.len();
            let preset = labels[preset_idx];
            let show_popup = ctx.knob_on(2);
            let focused = ctx.state.sandbox.is_text_focused(id) && !disabled;
            let text = ctx.state.sandbox.get_text(id, preset).to_owned();

            let ctrl_r = Rect::new(o.x, o.y, stage.size.x.min(260.0), stage.size.y.min(34.0));
            let mut desc = ComboboxDesc::new(
                ctrl_r,
                vec![
                    ComboItem::new("segoe", "Segoe UI Variable"),
                    ComboItem::new("cascadia", "Cascadia Mono"),
                    ComboItem::new("consolas", "Consolas"),
                ],
            );
            desc.disabled = disabled;
            desc.placeholder = "Type or pick font...".to_owned();

            let mut combo = ComboboxState::new(&desc);
            combo.set_query(&desc, text.as_str());
            combo.set_open(show_popup && !disabled);

            let mut combo_ctrl = ctx.canvas.control_state(node, disabled, false);
            combo_ctrl.focused = focused;
            if disabled {
                combo_ctrl.phase = PointerPhase::Idle;
            }

            let display = if text.is_empty() {
                desc.placeholder.as_str()
            } else {
                text.as_str()
            };
            let text_r = Rect::new(
                ctrl_r.origin.x + 10.0,
                ctrl_r.origin.y,
                (ctrl_r.width() - 36.0).max(20.0),
                ctrl_r.height(),
            );
            let mut trig_glyphs = shape_centered_y(ctx, display, text_r, text_r.origin.x, 13.0);
            let mut out = emit_combobox_trigger(node, &desc, &combo, combo_ctrl, &mut trig_glyphs);

            if show_popup && !disabled && stage.size.y >= 110.0 {
                let filtered = combo.filtered();
                let visible_rows = filtered.len().max(1);
                let popup_h = (COMBO_PADDING * 2.0 + visible_rows as f32 * COMBO_ROW)
                    .min((stage.max().y - ctrl_r.max().y - 4.0).max(40.0));
                let popup_r = Rect::new(
                    ctrl_r.origin.x,
                    ctrl_r.max().y + 4.0,
                    ctrl_r.width(),
                    popup_h,
                );
                let mut popup_glyphs = Vec::new();
                for (row, &item_idx) in filtered.iter().enumerate() {
                    let row_r = Rect::new(
                        popup_r.origin.x + 12.0,
                        popup_r.origin.y + COMBO_PADDING + row as f32 * COMBO_ROW,
                        (popup_r.width() - 24.0).max(20.0),
                        COMBO_ROW,
                    );
                    if row_r.max().y > popup_r.max().y + 1.0 {
                        break;
                    }
                    popup_glyphs.extend(shape_centered_y(
                        ctx,
                        &desc.items[item_idx].label,
                        row_r,
                        row_r.origin.x,
                        12.5,
                    ));
                }
                let popup_out = emit_combobox_popup(
                    &desc,
                    &combo,
                    popup_r,
                    combo.highlighted(),
                    &mut popup_glyphs,
                );
                merge_child(&mut out, ctx.part(20), popup_out);
                out.flatten_overlays_for_preview();
            }
            ctx.canvas.widget_output(id, node, &out);

            if focused {
                format!(
                    "{} • \"{text}\" • {}",
                    id.module_name(),
                    ctx.state.locale.demo_pick("Focused", "已聚焦")
                )
            } else {
                format!("{} • \"{text}\"", id.module_name())
            }
        }

        WidgetCatalogId::SwipeControl => {
            let side_idx = sandbox_selected_opt(ctx, id).unwrap_or_else(|| knob_index(ctx, 1)) % 3;
            let side = match side_idx {
                0 => SwipeSide::Closed,
                1 => SwipeSide::Left,
                _ => SwipeSide::Right,
            };
            // 左右留出滑动平移余量，确保 `content_rect` 向左/向右滑出时仍位于舞台内。
            let sw_w = if stage.size.x >= 360.0 {
                (stage.size.x - 192.0).clamp(160.0, 300.0)
            } else {
                stage.size.x.min(300.0)
            };
            let sw_x = if stage.size.x >= 360.0 {
                o.x + (stage.size.x - sw_w) * 0.5
            } else {
                o.x
            };
            let sw_r = Rect::new(sw_x, o.y, sw_w, 48.0);
            let desc = SwipeControlDesc::new(sw_r).side(side).disabled(disabled);
            let content = desc.content_rect();
            let mut glyphs = shape_centered_y(
                ctx,
                "Swipe a list row",
                content,
                content.origin.x + 12.0,
                12.5,
            );
            // 仅在对应操作槽真实露出时绘制槽位文字，避免关闭态或被遮挡槽位的文字穿透内容卡片。
            match side {
                SwipeSide::Closed => {}
                SwipeSide::Left => {
                    glyphs.extend(shape_centered(ctx, "Archive", desc.right_rect(), 11.0));
                }
                SwipeSide::Right => {
                    glyphs.extend(shape_centered(ctx, "Delete", desc.left_rect(), 11.0));
                }
            }
            let out = emit_swipe_control(node, &desc, state, &mut glyphs);
            ctx.canvas.widget_output(id, node, &out);

            let side_label = match side {
                SwipeSide::Closed => ctx.state.locale.demo_pick("Closed", "收起"),
                SwipeSide::Left => ctx.state.locale.demo_pick("Left", "左滑"),
                SwipeSide::Right => ctx.state.locale.demo_pick("Right", "右滑"),
            };
            format!("{} • {side_label}", id.module_name())
        }

        WidgetCatalogId::TokenView => {
            let tokens = ["Rust", "WinUI", "GPU"];
            let sel = match knob_index(ctx, 2) % 4 {
                0 => None,
                n => Some(n - 1),
            };
            let tv_r = Rect::new(o.x, o.y, stage.size.x.min(280.0), stage.size.y.min(38.0));
            let desc = TokenViewDesc::new(tv_r, tokens.iter().map(|&s| s.to_owned()).collect())
                .with_removable(ctx.knob_on(1))
                .with_selected_index(sel);
            let out = emit_token_view_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            });
            ctx.canvas.widget_output(id, node, &out);

            let status = sel.map_or(ctx.state.locale.demo_pick("None", "未选中"), |i| {
                tokens[i]
            });
            format!("{} • {status}", id.module_name())
        }

        WidgetCatalogId::ShortcutKeyVisual => {
            let (preset_label, keys) = match knob_index(ctx, 1) % 3 {
                0 => (
                    "Win+Shift+T",
                    vec!["Meta".to_owned(), "Shift".to_owned(), "T".to_owned()],
                ),
                1 => ("Ctrl+K", vec!["Ctrl".to_owned(), "K".to_owned()]),
                _ => ("Alt+Enter", vec!["Alt".to_owned(), "Enter".to_owned()]),
            };
            let (dialect_label, dialect) = if knob_index(ctx, 2) % 2 == 1 {
                ("macOS", KeyDisplayDialect::MacOs)
            } else {
                ("Windows", KeyDisplayDialect::Windows)
            };
            let skv_r = Rect::new(o.x, o.y, stage.size.x.min(240.0), stage.size.y.min(36.0));
            let desc = ShortcutKeyVisualDesc::new_with_dialect(skv_r, keys, dialect);
            let out = emit_shortcut_key_visual_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            });
            ctx.canvas.widget_output(id, node, &out);

            format!("{} • {preset_label} ({dialect_label})", id.module_name())
        }

        _ => return false,
    };

    // 卡片顶部标题与实时状态反馈（仅按钮类控件展示点击计数，其余控件展示清晰状态值）。
    ctx.canvas.text(
        &title_text,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 12.0,
            rect.size.x - 32.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    true
}
