//! `text_and_form` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use unbound_input::HitRegion;
use unbound_math::{Rect, Vec2};
use unbound_text::selection::merge_line_rects;
use unbound_text::{TextSpan, TextStyle};
use unbound_theme::Token;
use unbound_widgets::autocomplete::{
    AutoCompleteDesc, AutoCompleteState, emit_autocomplete_with_suggestions,
};
use unbound_widgets::cascader::{CascaderDesc, CascaderOption, emit_cascader};
use unbound_widgets::descriptions::{
    DESCRIPTION_ROW_HEIGHT, DescriptionsDesc, DescriptionsState, emit_descriptions_with_glyphs,
};
use unbound_widgets::expression_number_box::{
    ExpressionNumberBoxDesc, emit_expression_number_box_with_shaper,
};
use unbound_widgets::file_drop::{FileDropDesc, FileDropState, emit_file_drop};
use unbound_widgets::form::{
    FormDesc, FormField, FormFieldDesc, FormLayout, emit_form_label, emit_form_message,
    emit_form_root, layout_form,
};
use unbound_widgets::headered_text_block::{
    HeaderedTextBlockDesc, emit_headered_text_block_with_shaper,
};
use unbound_widgets::hotkey_input::{HotkeyInputDesc, emit_hotkey_input_with_text_ctx};
use unbound_widgets::markdown_text_block::{
    MarkdownBlock, MarkdownTextBlockDesc, MarkdownTextBlockState, emit_markdown_text_block,
};
use unbound_widgets::number_input::{
    NumberInputDesc, NumberInputState, emit_number_input, evaluate_expression,
};
use unbound_widgets::password_box::{PasswordBoxDesc, PasswordBoxState, emit_password_box};
use unbound_widgets::pin_input::{PinInputDesc, emit_pin_input};
use unbound_widgets::primitive::{glyphs as push_glyphs, outlined, surface};
use unbound_widgets::property_grid::{
    PropertyDesc, PropertyGridDesc, PropertyGridState, PropertySection, PropertyValue,
    emit_property_grid,
};
use unbound_widgets::query_builder::{
    QueryBuilderDesc, QueryCombinator, QueryRule, emit_query_builder,
};
use unbound_widgets::rich_edit_box::{RichEditBoxDesc, emit_rich_edit_box};
use unbound_widgets::rich_suggest_box::{
    RichSuggestBoxDesc, emit_rich_suggest_box_with_shaper, extract_prefix_trigger,
};
use unbound_widgets::rich_text::{BlockKind, RichTextDesc, emit_rich_text, parse_markdown};
use unbound_widgets::rich_text_block_overflow::{
    RichTextBlockOverflowDesc, emit_rich_text_block_overflow_with_shaper,
};
use unbound_widgets::rich_text_line::{
    ColoredGlyphQuad, RichTextLineDesc, SpanDecoration, emit_rich_text_line,
};
use unbound_widgets::schema_form::{
    SchemaFieldKind, SchemaFieldSpec, SchemaFormDesc, SchemaFormState, SchemaValue,
    emit_schema_form,
};
use unbound_widgets::tag_input::{
    TAG_GAP, TAG_HEIGHT, TAG_INSET, TagInputDesc, emit_tag_input, layout_tags,
};
use unbound_widgets::text_area::{
    TextAreaDesc, TextAreaState, TextAreaVisual, emit_text_area, logical_lines,
};
use unbound_widgets::text_block::{TextBlockDesc, emit_text_block_with_shaper};
use unbound_widgets::text_input::{
    TextEditState, TextInputDesc, TextInputVisual, ValidationState, emit_text_input,
};
use unbound_widgets::transfer::{TransferDesc, emit_transfer};
use unbound_widgets::{PointerPhase, WidgetCatalogId, WidgetOutput};

use crate::canvas::{AlignX, AlignY};
use crate::editor::{caret_x, preedit_underline, selection_span};
use crate::pages::{DemoCtx, KnobSpec};
use crate::state::ComponentSandboxState;

// 各组件的专属属性旋钮定义。
const KNOBS_TEXT_BOX: &[KnobSpec] = &[
    KnobSpec::segmented("Validation", &["None", "Warning", "Error"], 0),
    KnobSpec::toggle("Clearable", true),
    KnobSpec::toggle("ReadOnly", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TEXT_BOX_MULTILINE: &[KnobSpec] = &[
    KnobSpec::toggle("ReadOnly", false),
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("LineHeight", 16.0, 28.0, 2.0, 20.0, "px"),
];

const KNOBS_PASSWORD_BOX: &[KnobSpec] = &[
    KnobSpec::toggle("Reveal", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_NUMBER_BOX: &[KnobSpec] = &[
    KnobSpec::slider("Fallback Value", 0.0, 100.0, 1.0, 42.0, ""),
    KnobSpec::segmented("Precision", &["0", "1", "2"], 1),
    KnobSpec::segmented("Unit", &["None", "px", "%"], 1),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_AUTO_SUGGEST_BOX: &[KnobSpec] = &[
    KnobSpec::toggle("Open Suggestions", true),
    KnobSpec::segmented("Highlighted", &["0", "1", "2"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_RICH_EDIT_BOX: &[KnobSpec] = &[
    KnobSpec::toggle("Bold", true),
    KnobSpec::toggle("Italic", false),
    KnobSpec::toggle("Underline", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_RICH_TEXT_BLOCK: &[KnobSpec] = &[
    KnobSpec::slider("Block Gap", 4.0, 16.0, 2.0, 8.0, "px"),
    KnobSpec::slider("Indent", 8.0, 32.0, 4.0, 18.0, "px"),
];

const KNOBS_RICH_TEXT_LINE: &[KnobSpec] = &[
    KnobSpec::segmented("Sample", &["Rust", "WGSL", "JSON"], 0),
    KnobSpec::slider("FontSize", 11.0, 18.0, 1.0, 13.0, "px"),
];

const KNOBS_TAG_INPUT: &[KnobSpec] = &[
    KnobSpec::slider("Max Tags", 2.0, 8.0, 1.0, 6.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_PIN_INPUT: &[KnobSpec] = &[
    KnobSpec::slider("Length", 4.0, 6.0, 1.0, 4.0, ""),
    KnobSpec::toggle("Masked", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_HOTKEY_INPUT: &[KnobSpec] = &[
    KnobSpec::toggle("Recording", false),
    KnobSpec::toggle("Conflict", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_CASCADER: &[KnobSpec] = &[
    KnobSpec::segmented(
        "Path",
        &[
            "UI / Layout / Flex",
            "UI / Widgets / Table",
            "GPU / Vulkan / Pass",
        ],
        0,
    ),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_FORM: &[KnobSpec] = &[
    KnobSpec::segmented("Layout", &["Vertical", "Horizontal"], 0),
    KnobSpec::toggle("Required", true),
    KnobSpec::toggle("Validation Error", false),
];

const KNOBS_SCHEMA_FORM: &[KnobSpec] = &[
    KnobSpec::toggle("Adaptive Label", true),
    KnobSpec::slider("Frame Budget", 4.0, 33.3, 0.5, 16.6, "ms"),
    KnobSpec::toggle("Auto Capture", true),
];

const KNOBS_DESCRIPTIONS: &[KnobSpec] = &[
    KnobSpec::segmented("Columns", &["1", "2", "3"], 1),
    KnobSpec::slider("Radius", 0.0, 12.0, 2.0, 4.0, "px"),
];

const KNOBS_PROPERTY_GRID: &[KnobSpec] = &[
    KnobSpec::toggle("Collapse Section", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_QUERY_BUILDER: &[KnobSpec] = &[
    KnobSpec::segmented("Combinator", &["AND", "OR"], 0),
    KnobSpec::slider("Rules", 1.0, 3.0, 1.0, 2.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TRANSFER: &[KnobSpec] = &[
    KnobSpec::slider("Target Count", 0.0, 5.0, 1.0, 2.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_FILE_DROP: &[KnobSpec] = &[
    KnobSpec::toggle("Multiple", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TEXT_BLOCK: &[KnobSpec] = &[
    KnobSpec::slider("FontSize", 11.0, 24.0, 1.0, 14.0, "px"),
    KnobSpec::toggle("Selected", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_RICH_TEXT_BLOCK_OVERFLOW: &[KnobSpec] = &[
    KnobSpec::slider("Column Gap", 4.0, 24.0, 2.0, 10.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_MARKDOWN_TEXT_BLOCK: &[KnobSpec] = &[
    KnobSpec::slider("Block Gap", 4.0, 16.0, 2.0, 8.0, "px"),
    KnobSpec::slider("Line Height", 16.0, 26.0, 2.0, 20.0, "px"),
    KnobSpec::slider("Indent", 8.0, 28.0, 4.0, 16.0, "px"),
];

const KNOBS_RICH_SUGGEST_BOX: &[KnobSpec] = &[
    KnobSpec::segmented("Trigger Prefix", &["@", "#", "/"], 0),
    KnobSpec::toggle("Show Popup", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_HEADERED_TEXT_BLOCK: &[KnobSpec] = &[
    KnobSpec::segmented("Sample", &["Maintainer", "License", "Renderer"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_EXPRESSION_NUMBER_BOX: &[KnobSpec] = &[
    KnobSpec::segmented("Unit", &["px", "ms", "None"], 0),
    KnobSpec::toggle("Disabled", false),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::TextBox => Some(KNOBS_TEXT_BOX),
        WidgetCatalogId::TextBoxMultiline => Some(KNOBS_TEXT_BOX_MULTILINE),
        WidgetCatalogId::PasswordBox => Some(KNOBS_PASSWORD_BOX),
        WidgetCatalogId::NumberBox => Some(KNOBS_NUMBER_BOX),
        WidgetCatalogId::AutoSuggestBox => Some(KNOBS_AUTO_SUGGEST_BOX),
        WidgetCatalogId::RichEditBox => Some(KNOBS_RICH_EDIT_BOX),
        WidgetCatalogId::RichTextBlock => Some(KNOBS_RICH_TEXT_BLOCK),
        WidgetCatalogId::RichTextLine => Some(KNOBS_RICH_TEXT_LINE),
        WidgetCatalogId::TagInput => Some(KNOBS_TAG_INPUT),
        WidgetCatalogId::PinInput => Some(KNOBS_PIN_INPUT),
        WidgetCatalogId::HotkeyInput => Some(KNOBS_HOTKEY_INPUT),
        WidgetCatalogId::Cascader => Some(KNOBS_CASCADER),
        WidgetCatalogId::Form => Some(KNOBS_FORM),
        WidgetCatalogId::SchemaForm => Some(KNOBS_SCHEMA_FORM),
        WidgetCatalogId::Descriptions => Some(KNOBS_DESCRIPTIONS),
        WidgetCatalogId::PropertyGrid => Some(KNOBS_PROPERTY_GRID),
        WidgetCatalogId::QueryBuilder => Some(KNOBS_QUERY_BUILDER),
        WidgetCatalogId::Transfer => Some(KNOBS_TRANSFER),
        WidgetCatalogId::FileDrop => Some(KNOBS_FILE_DROP),
        WidgetCatalogId::TextBlock => Some(KNOBS_TEXT_BLOCK),
        WidgetCatalogId::RichTextBlockOverflow => Some(KNOBS_RICH_TEXT_BLOCK_OVERFLOW),
        WidgetCatalogId::MarkdownTextBlock => Some(KNOBS_MARKDOWN_TEXT_BLOCK),
        WidgetCatalogId::RichSuggestBox => Some(KNOBS_RICH_SUGGEST_BOX),
        WidgetCatalogId::HeaderedTextBlock => Some(KNOBS_HEADERED_TEXT_BLOCK),
        WidgetCatalogId::ExpressionNumberBox => Some(KNOBS_EXPRESSION_NUMBER_BOX),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::TextBox => Some(
            "let desc = TextInputDesc::new(rect)\n    .with_placeholder(\"Enter project name...\")\n    .with_validation(ValidationState::None)\n    .clearable(true);\nlet visual = TextInputVisual { caret: caret_rect, selection, preedit, caret_visible: true };\nemit_text_input(node, &desc, state, &edit, &visual, &mut glyphs);",
        ),
        WidgetCatalogId::TextBoxMultiline => Some(
            "let mut desc = TextAreaDesc::new(rect);\ndesc.line_height = 20.0;\nlet lines = logical_lines(area.text());\nlet visual = TextAreaVisual { caret: caret_rect, selection, caret_visible: true };\nemit_text_area(node, &desc, &area, state, &visual, &mut glyphs);",
        ),
        WidgetCatalogId::PasswordBox => Some(
            "let desc = PasswordBoxDesc::new(rect).with_placeholder(\"Enter password...\");\nlet mut pw = PasswordBoxState::with_text(\"hunter2\");\npw.reveal = false;\nemit_password_box(node, &desc, &pw, state, &mut glyphs);",
        ),
        WidgetCatalogId::NumberBox => Some(
            "let mut desc = NumberInputDesc::new(rect, 0.0, 100.0);\ndesc.precision = 1;\ndesc.unit = \"px\".to_owned();\nlet num = NumberInputState::new(42.0);\nemit_number_input(node, &desc, &num, state, &mut glyphs);",
        ),
        WidgetCatalogId::AutoSuggestBox => Some(
            "let ac_state = AutoCompleteState { query: query.into(), highlighted: 0, open: true };\nlet filtered: Vec<String> = ac_state.filter(&candidates).into_iter().map(str::to_owned).collect();\nlet desc = AutoCompleteDesc::new(rect, &ac_state.query, filtered.len()).with_suggestions(filtered, ac_state.open);\nemit_autocomplete_with_suggestions(node, &desc, state, Some(0), &label_g, &list_g);",
        ),
        WidgetCatalogId::RichEditBox => Some(
            "let desc = RichEditBoxDesc::new(edit_rect, \"Design Notes\")\n    .with_marks(true, false, false);\nemit_rich_edit_box(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::RichTextBlock => Some(
            "let desc = RichTextDesc::new(rect).with_label(\"Release Notes\");\nlet doc = parse_markdown(\"# Release Notes\\n\\nBody with **bold** and `code`.\");\nlet layout = desc.layout(&doc, &heights);\nemit_rich_text(node, &desc, &doc, &layout, &glyphs, state);",
        ),
        WidgetCatalogId::RichTextLine => Some(
            "let desc = RichTextLineDesc::new(rect, line, spans)\n    .with_base_style(TextStyle::monospace(13.0))\n    .with_monospace(true);\nemit_rich_text_line(node, &desc, &colored_quads, &decorations, state);",
        ),
        WidgetCatalogId::TagInput => Some(
            "let desc = TagInputDesc::new(rect);\nlet layout = layout_tags(&desc, &tag_state, |t| t.chars().count() as f32 * 7.2);\nemit_tag_input(node, &desc, &tag_state, state, &layout, &mut glyphs);",
        ),
        WidgetCatalogId::PinInput => Some(
            "let desc = PinInputDesc::new(rect, 4, digits.len()).with_masked(false);\nemit_pin_input(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::HotkeyInput => Some(
            "let mut desc = HotkeyInputDesc::new(rect, &hotkey_text);\ndesc.recording = is_focused;\nemit_hotkey_input_with_text_ctx(node, &desc, state, &glyphs, Some(&mut text_ctx));",
        ),
        WidgetCatalogId::Cascader => Some(
            "let options = vec![CascaderOption::branch(\"ui\", \"UI\", vec![CascaderOption::leaf(\"flex\", \"Flex\")])];\nlet desc = CascaderDesc::new(rect, options, vec![\"UI / Layout / Flex\".into()]);\nemit_cascader(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::Form => Some(
            "let desc = FormDesc::new(rect);\nlet fields = [FormField::new(1, FormFieldDesc::new(\"Display Name\").required(true))];\nlet layouts = layout_form(&desc, &fields);\nemit_form_label(&fields[0], &layouts[0], &mut lbl_glyphs);",
        ),
        WidgetCatalogId::SchemaForm => Some(
            "let desc = SchemaFormDesc::new(rect, fields.clone()).with_adaptive_label_column(true);\nlet sf_state = SchemaFormState::from_schema(&fields);\nemit_schema_form(node, &desc, &sf_state, state, &glyphs);",
        ),
        WidgetCatalogId::Descriptions => Some(
            "let desc = DescriptionsDesc::new(rect, \"Engine Details\")\n    .columns(2)\n    .item(\"Engine\", \"Unbound UI\")\n    .item(\"Backend\", \"Vulkan 1.3\");\nemit_descriptions_with_glyphs(node, &desc, &DescriptionsState::new(), state, &glyphs);",
        ),
        WidgetCatalogId::PropertyGrid => Some(
            "let desc = PropertyGridDesc::new(rect, vec![section]);\nlet pg_state = PropertyGridState::new();\nemit_property_grid(node, &desc, &pg_state, &glyphs, state);",
        ),
        WidgetCatalogId::QueryBuilder => Some(
            "let desc = QueryBuilderDesc::new(rect, QueryCombinator::And, rules);\nemit_query_builder(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::Transfer => Some(
            "let desc = TransferDesc::new(rect, source_count, target_count);\nemit_transfer(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::FileDrop => Some(
            "let mut desc = FileDropDesc::new(rect);\ndesc.accept_multiple = true;\nemit_file_drop(node, &desc, &FileDropState::new(), state, &mut glyphs);",
        ),
        WidgetCatalogId::TextBlock => Some(
            "let desc = TextBlockDesc::new(rect, \"Fluent typography sample\").with_font_size(14.0);\nemit_text_block_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::RichTextBlockOverflow => Some(
            "let desc = RichTextBlockOverflowDesc::new(rect, col1, col2).with_gap(10.0);\nemit_rich_text_block_overflow_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::MarkdownTextBlock => Some(
            "let desc = MarkdownTextBlockDesc::new(rect).with_block_gap(8.0);\nlet md = MarkdownTextBlockState::from_markdown(source);\nemit_markdown_text_block(node, &desc, &md, state, &glyphs);",
        ),
        WidgetCatalogId::RichSuggestBox => Some(
            "let desc = RichSuggestBoxDesc::new(rect, \"Type @ to mention...\").with_prefix(\"@\").with_text(text);\nemit_rich_suggest_box_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::HeaderedTextBlock => Some(
            "let desc = HeaderedTextBlockDesc::new(rect, \"Maintainer\", \"Unbound UI Core Team\");\nemit_headered_text_block_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::ExpressionNumberBox => Some(
            "let desc = ExpressionNumberBoxDesc::new(rect, \"1280 / 2 + 64\");\nlet result = desc.evaluated();\nemit_expression_number_box_with_shaper(node, &desc, state, shaper);",
        ),
        _ => None,
    }
}

/// 读取控件当前的真实编辑状态；尚未进入编辑态时以默认演示文案初始化（光标置于末尾）。
fn resolve_edit_state(sandbox: &ComponentSandboxState, id: WidgetCatalogId) -> TextEditState {
    if let Some(edit) = sandbox.text_edit(id) {
        return edit.clone();
    }
    let default = ComponentSandboxState::default_text_for(id);
    let text = sandbox.get_text(id, default);
    TextEditState::with_text(text)
}

/// 计算单行输入框的光标、选区与 IME 预编辑下划线几何。
fn build_single_line_visual(
    labels: &mut crate::gallery::Labels,
    edit: &TextEditState,
    text_rect: Rect,
    font_size: f32,
    focused: bool,
) -> TextInputVisual {
    let text = edit.text();
    let max_x = text_rect.max().x.max(text_rect.origin.x);
    let cx = (text_rect.origin.x + caret_x(labels, text, edit.cursor(), font_size))
        .clamp(text_rect.origin.x, max_x);
    let caret_h = (font_size + 4.0).min(text_rect.size.y).max(12.0);
    let caret_y = text_rect.origin.y + (text_rect.size.y - caret_h) * 0.5;
    let caret = Rect::new(cx, caret_y, 1.5, caret_h);

    let selection = if focused {
        selection_span(labels, edit, font_size).map(|(from, to)| {
            let x0 = (text_rect.origin.x + from).clamp(text_rect.origin.x, max_x);
            let x1 = (text_rect.origin.x + to).clamp(text_rect.origin.x, max_x);
            Rect::new(x0, caret_y, (x1 - x0).max(2.0), caret_h)
        })
    } else {
        None
    };

    let preedit = if focused {
        preedit_underline(labels, edit, font_size, text_rect)
    } else {
        None
    };

    TextInputVisual {
        caret,
        selection,
        preedit,
        caret_visible: true,
    }
}

/// 向未内置光标槽位的控件输出追加 1.5px 文本插入符。
fn append_caret(out: &mut WidgetOutput, x: f32, y: f32, height: f32, z: u16) {
    out.primitives.push(surface(
        Rect::new(x, y, 1.5, height.max(12.0)),
        0.0,
        Token::TEXT_PRIMARY,
        z,
    ));
}

/// 生成舞台顶部简洁的状态标题（无任何点击计数垃圾文案）。
fn stage_header_text(ctx: &DemoCtx<'_, '_>, id: WidgetCatalogId) -> String {
    let module = id.module_name();
    match id {
        WidgetCatalogId::TagInput => format!(
            "{module} • {} {}",
            ctx.state.sandbox.tag_input.tags().len(),
            ctx.state.locale.pick("tags", "个标签")
        ),
        WidgetCatalogId::HotkeyInput => {
            if ctx.state.sandbox.is_text_focused(id) {
                format!(
                    "{module} • {}",
                    ctx.state
                        .locale
                        .pick("Press shortcut (Esc to cancel)", "请按下快捷键（Esc 取消）")
                )
            } else {
                format!("{module} • {}", ctx.state.sandbox.hotkey_text)
            }
        }
        WidgetCatalogId::TextBox
        | WidgetCatalogId::TextBoxMultiline
        | WidgetCatalogId::PasswordBox
        | WidgetCatalogId::NumberBox
        | WidgetCatalogId::AutoSuggestBox
        | WidgetCatalogId::RichEditBox
        | WidgetCatalogId::PinInput
        | WidgetCatalogId::RichSuggestBox
        | WidgetCatalogId::ExpressionNumberBox => {
            if ctx.state.sandbox.is_text_focused(id) {
                format!(
                    "{module} • {}",
                    ctx.state
                        .locale
                        .pick("Focused (Esc to blur)", "已聚焦（Esc 退出编辑）")
                )
            } else {
                format!(
                    "{module} • {}",
                    ctx.state.locale.pick("Click to type", "点击即可直接键入")
                )
            }
        }
        _ => module.to_owned(),
    }
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
#[allow(clippy::too_many_lines)]
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    if knobs_for(id).is_none() {
        return false;
    }

    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let title_text = stage_header_text(ctx, id);

    ctx.canvas.text(
        &title_text,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 12.0,
            rect.size.x - 32.0,
            18.0,
        ),
        11.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    let stage = Rect::new(
        rect.origin.x + 24.0,
        rect.origin.y + 42.0,
        (rect.size.x - 48.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);

    let node = ctx.part(1);

    let output = match id {
        WidgetCatalogId::TextBox => {
            let validation = match ctx.knob(0).round().max(0.0) as usize {
                1 => ValidationState::Warning,
                2 => ValidationState::Error,
                _ => ValidationState::None,
            };
            let clearable = ctx.knob_on(1);
            let read_only = ctx.knob_on(2);
            let disabled = ctx.knob_on(3);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(360.0),
                32.0_f32.min(stage.size.y),
            );
            let placeholder = "Enter project name...";
            let desc = TextInputDesc::new(ctrl_rect)
                .with_placeholder(placeholder)
                .with_validation(validation)
                .clearable(clearable)
                .read_only(read_only)
                .disabled(disabled);
            let edit = resolve_edit_state(&ctx.state.sandbox, id);
            let right_pad = if clearable { 38.0 } else { 10.0 };
            let text_rect = Rect::new(
                ctrl_rect.origin.x + 10.0,
                ctrl_rect.origin.y,
                (ctrl_rect.size.x - 10.0 - right_pad).max(16.0),
                ctrl_rect.size.y,
            );
            let visual =
                build_single_line_visual(ctx.canvas.labels, &edit, text_rect, 13.0, focused);
            let display = if edit.text().is_empty() {
                placeholder
            } else {
                edit.text()
            };
            let mut glyphs = ctx.canvas.shape(
                display,
                Vec2::new(
                    text_rect.origin.x,
                    ctrl_rect.origin.y + (ctrl_rect.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            emit_text_input(node, &desc, state, &edit, &visual, &mut glyphs)
        }
        WidgetCatalogId::TextBoxMultiline => {
            let read_only = ctx.knob_on(0);
            let disabled = ctx.knob_on(1);
            let line_height = ctx.knob(2).clamp(16.0, 28.0);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let mut desc = TextAreaDesc::new(stage);
            desc.placeholder = "Write release notes or commit summary...".to_owned();
            desc.read_only = read_only;
            desc.disabled = disabled;
            desc.line_height = line_height;

            let edit = resolve_edit_state(&ctx.state.sandbox, id);
            let mut area = TextAreaState::new();
            area.edit = edit;
            let text = area.text();
            let text_rect = desc.text_rect();
            let lines = logical_lines(text);
            let cursor = area.edit.cursor().min(text.len());
            let caret_line_idx = TextAreaState::line_index(&lines, cursor).unwrap_or(0);
            let sel_range = if focused { area.edit.selection() } else { None };

            let mut glyphs = Vec::new();
            let mut sel_rects = Vec::new();
            if text.is_empty() {
                glyphs.extend(ctx.canvas.shape(
                    &desc.placeholder,
                    Vec2::new(text_rect.origin.x, text_rect.origin.y + 4.0),
                    13.0,
                ));
            } else {
                for (idx, line) in lines.iter().enumerate() {
                    let y = text_rect.origin.y + 4.0 + idx as f32 * line_height;
                    if y + 14.0 > text_rect.max().y {
                        break;
                    }
                    let slice = &text[line.start..line.end];
                    if !slice.is_empty() {
                        glyphs.extend(ctx.canvas.shape(
                            slice,
                            Vec2::new(text_rect.origin.x, y),
                            13.0,
                        ));
                    }
                    if let Some((sel_s, sel_e)) = sel_range {
                        let ov_s = sel_s.max(line.start);
                        let ov_e = sel_e.min(line.end);
                        if ov_s < ov_e || (sel_s <= line.end && sel_e > line.end) {
                            let sx0 = text_rect.origin.x
                                + caret_x(
                                    ctx.canvas.labels,
                                    slice,
                                    ov_s.saturating_sub(line.start),
                                    13.0,
                                );
                            let sx1 = text_rect.origin.x
                                + caret_x(
                                    ctx.canvas.labels,
                                    slice,
                                    ov_e.saturating_sub(line.start),
                                    13.0,
                                );
                            let max_w = (text_rect.max().x - sx0).max(0.0);
                            sel_rects.push(Rect::new(
                                sx0,
                                y - 1.0,
                                (sx1 - sx0).max(4.0).min(max_w),
                                (line_height - 2.0).max(14.0),
                            ));
                        }
                    }
                }
            }

            let caret_rect = if let Some(line) = lines.get(caret_line_idx) {
                let slice = &text[line.start..line.end];
                let rel = cursor.saturating_sub(line.start).min(slice.len());
                let cx = (text_rect.origin.x + caret_x(ctx.canvas.labels, slice, rel, 13.0)).clamp(
                    text_rect.origin.x,
                    (text_rect.max().x - 2.0).max(text_rect.origin.x),
                );
                let cy = (text_rect.origin.y + 3.0 + caret_line_idx as f32 * line_height)
                    .min((text_rect.max().y - line_height).max(text_rect.origin.y));
                Rect::new(cx, cy, 1.5, (line_height - 4.0).max(12.0))
            } else {
                Rect::new(
                    text_rect.origin.x,
                    text_rect.origin.y + 3.0,
                    1.5,
                    (line_height - 4.0).max(12.0),
                )
            };

            let visual = TextAreaVisual {
                caret: caret_rect,
                selection: merge_line_rects(&sel_rects, 2.0),
                caret_visible: true,
            };
            emit_text_area(node, &desc, &area, state, &visual, &mut glyphs)
        }
        WidgetCatalogId::PasswordBox => {
            let reveal = ctx.knob_on(0);
            let disabled = ctx.knob_on(1);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let pw_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(300.0),
                32.0_f32.min(stage.size.y),
            );
            let placeholder = "Enter password...";
            let desc = PasswordBoxDesc::new(pw_r)
                .with_placeholder(placeholder)
                .disabled(disabled);
            let edit = resolve_edit_state(&ctx.state.sandbox, id);
            let mut pw = PasswordBoxState::with_text(edit.text());
            pw.reveal = reveal;
            let display = if pw.text.is_empty() {
                placeholder.to_owned()
            } else {
                pw.display_text()
            };
            let mut glyphs = ctx.canvas.shape(
                &display,
                Vec2::new(
                    pw_r.origin.x + 10.0,
                    pw_r.origin.y + (pw_r.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            let mut out = emit_password_box(node, &desc, &pw, state, &mut glyphs);
            if focused {
                let raw = edit.text();
                let cur = edit.cursor().min(raw.len());
                let disp_cursor = if pw.text.is_empty() {
                    0
                } else if reveal {
                    cur
                } else {
                    // 掩码模式下每个字符等宽映射为圆点符号，按字符数换算字节偏移。
                    let char_count = raw[..cur].chars().count();
                    display
                        .char_indices()
                        .nth(char_count)
                        .map_or(display.len(), |(byte_idx, _)| byte_idx)
                };
                let max_x = (pw_r.max().x - 40.0).max(pw_r.origin.x + 10.0);
                let cx = (pw_r.origin.x
                    + 10.0
                    + caret_x(ctx.canvas.labels, &display, disp_cursor, 13.0))
                .clamp(pw_r.origin.x + 10.0, max_x);
                append_caret(
                    &mut out,
                    cx,
                    pw_r.origin.y + 7.0,
                    pw_r.size.y - 14.0,
                    desc.z + 4,
                );
            }
            out
        }
        WidgetCatalogId::NumberBox => {
            let fallback_val = f64::from(ctx.knob(0));
            let precision = (ctx.knob(1).round().max(0.0) as usize).min(2) as u8;
            let unit = match ctx.knob(2).round().max(0.0) as usize {
                1 => "px",
                2 => "%",
                _ => "",
            };
            let disabled = ctx.knob_on(3);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(260.0),
                32.0_f32.min(stage.size.y),
            );
            let mut desc = NumberInputDesc::new(ctrl_rect, 0.0, 100.0);
            desc.precision = precision;
            desc.unit = unit.to_owned();
            desc.disabled = disabled;

            let maybe_edit = ctx.state.sandbox.text_edit(id).cloned();
            let numeric_val = maybe_edit
                .as_ref()
                .and_then(|e| evaluate_expression(e.text()))
                .unwrap_or(fallback_val)
                .clamp(desc.min, desc.max);
            let mut number = NumberInputState::new(numeric_val);
            let (display_text, caret_cursor) = if focused {
                let edit = maybe_edit
                    .unwrap_or_else(|| TextEditState::with_text(number.format_value(&desc)));
                number.begin_edit(&desc);
                let cur = edit.cursor();
                (edit.text().to_owned(), Some(cur))
            } else {
                (number.display_text(&desc), None)
            };

            let mut glyphs = ctx.canvas.shape(
                &display_text,
                Vec2::new(
                    ctrl_rect.origin.x + 10.0,
                    ctrl_rect.origin.y + (ctrl_rect.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            let mut out = emit_number_input(node, &desc, &number, state, &mut glyphs);
            if let Some(cursor) = caret_cursor {
                let max_x = (ctrl_rect.max().x - 76.0).max(ctrl_rect.origin.x + 10.0);
                let cx = (ctrl_rect.origin.x
                    + 10.0
                    + caret_x(ctx.canvas.labels, &display_text, cursor, 13.0))
                .clamp(ctrl_rect.origin.x + 10.0, max_x);
                append_caret(
                    &mut out,
                    cx,
                    ctrl_rect.origin.y + 7.0,
                    ctrl_rect.size.y - 14.0,
                    desc.z + 2,
                );
            }
            out
        }
        WidgetCatalogId::AutoSuggestBox => {
            let open_knob = ctx.knob_on(0);
            let highlighted_knob = (ctx.knob(1).round().max(0.0) as usize).min(2);
            let disabled = ctx.knob_on(2);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(340.0),
                32.0_f32.min(stage.size.y),
            );
            let edit = resolve_edit_state(&ctx.state.sandbox, id);
            let query = edit.text();
            let candidates: Vec<String> = [
                "Button",
                "ToggleButton",
                "SplitButton",
                "DropDownButton",
                "RepeatButton",
                "HyperlinkButton",
                "AutoSuggestBox",
                "TextBox",
                "ComboBox",
                "NavigationView",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let open = (open_knob || focused) && !disabled;
            let ac_state = AutoCompleteState {
                query: query.to_owned(),
                highlighted: highlighted_knob,
                open,
            };
            let max_rows = ((stage.size.y - 44.0) / 26.0).floor().clamp(1.0, 5.0) as usize;
            let suggestions: Vec<String> = ac_state
                .filter(&candidates)
                .into_iter()
                .take(max_rows)
                .map(str::to_owned)
                .collect();
            let highlighted = if suggestions.is_empty() {
                None
            } else {
                Some(highlighted_knob.min(suggestions.len() - 1))
            };
            let desc = AutoCompleteDesc::new(ctrl_rect, query, suggestions.len())
                .with_suggestions(suggestions.clone(), open && !suggestions.is_empty());
            let display = if query.is_empty() {
                "Search controls..."
            } else {
                query
            };
            let label_glyphs = ctx.canvas.shape(
                display,
                Vec2::new(
                    ctrl_rect.origin.x + 10.0,
                    ctrl_rect.origin.y + (ctrl_rect.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            let mut suggestion_glyphs = Vec::new();
            if open && !suggestions.is_empty() {
                for (idx, item) in suggestions.iter().enumerate() {
                    let row_r = Rect::new(
                        ctrl_rect.origin.x + 12.0,
                        ctrl_rect.max().y + 8.0 + idx as f32 * 26.0,
                        (ctrl_rect.width() - 24.0).max(16.0),
                        24.0,
                    );
                    let (q, _) =
                        ctx.canvas
                            .layout_text(item, row_r, 12.0, AlignX::Start, AlignY::Center);
                    suggestion_glyphs.extend(q);
                }
            }
            let mut out = emit_autocomplete_with_suggestions(
                node,
                &desc,
                state,
                highlighted,
                &label_glyphs,
                &suggestion_glyphs,
            );
            if focused {
                let max_x = (ctrl_rect.max().x - 24.0).max(ctrl_rect.origin.x + 10.0);
                let cx = (ctrl_rect.origin.x
                    + 10.0
                    + caret_x(ctx.canvas.labels, query, edit.cursor(), 13.0))
                .clamp(ctrl_rect.origin.x + 10.0, max_x);
                append_caret(
                    &mut out,
                    cx,
                    ctrl_rect.origin.y + 7.0,
                    ctrl_rect.size.y - 14.0,
                    desc.z + 4,
                );
            }
            out
        }
        WidgetCatalogId::RichEditBox => {
            let bold = ctx.knob_on(0);
            let italic = ctx.knob_on(1);
            let underline = ctx.knob_on(2);
            let disabled = ctx.knob_on(3);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let toolbar_h = 28.0;
            let toolbar_r = Rect::new(stage.origin.x, stage.origin.y, stage.size.x, toolbar_h);
            let edit_y = stage.origin.y + toolbar_h + 6.0;
            let edit_h = (stage.size.y - toolbar_h - 6.0).max(68.0);
            let edit_r = Rect::new(stage.origin.x, edit_y, stage.size.x, edit_h);

            let mut out = WidgetOutput::default();
            out.primitives
                .push(surface(toolbar_r, 4.0, Token::SURFACE_SUNKEN, 700));

            let marks = [("B", bold), ("I", italic), ("U", underline)];
            for (idx, (label_txt, active)) in marks.into_iter().enumerate() {
                let btn_r = Rect::new(
                    toolbar_r.origin.x + 6.0 + idx as f32 * 28.0,
                    toolbar_r.origin.y + 4.0,
                    22.0,
                    20.0,
                );
                let fill = if active && !disabled {
                    Token::PRIMARY_SOFT
                } else {
                    Token::CONTROL_FILL
                };
                let stroke = if active && !disabled {
                    Token::PRIMARY
                } else {
                    Token::NONE
                };
                out.primitives
                    .push(outlined(btn_r, 3.0, fill, stroke, 1.0, 0.0, 702));
                let (btn_g, _) =
                    ctx.canvas
                        .layout_text(label_txt, btn_r, 11.0, AlignX::Center, AlignY::Center);
                let text_color = if disabled {
                    Token::TEXT_DISABLED
                } else if active {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                };
                push_glyphs(
                    &btn_g,
                    text_color,
                    704,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }

            // 在工具栏右侧显示当前激活的富文本格式摘要，便于直观验证旋钮生效。
            let status_txt = format!(
                "{}{}{}",
                if bold { "Bold " } else { "" },
                if italic { "Italic " } else { "" },
                if underline { "Underline" } else { "" },
            );
            let status_display = if status_txt.is_empty() {
                "Plain text"
            } else {
                status_txt.trim_end()
            };
            let status_r = Rect::new(
                toolbar_r.origin.x + 96.0,
                toolbar_r.origin.y,
                (toolbar_r.size.x - 104.0).max(40.0),
                toolbar_h,
            );
            let (status_g, _) =
                ctx.canvas
                    .layout_text(status_display, status_r, 11.0, AlignX::End, AlignY::Center);
            push_glyphs(
                &status_g,
                Token::TEXT_SECONDARY,
                704,
                &mut out.primitives,
                &mut out.payloads,
            );

            let desc = RichEditBoxDesc::new(edit_r, "Design Notes")
                .with_marks(bold, italic, underline)
                .disabled(disabled);
            let editor = desc.editor_rect();
            let edit = resolve_edit_state(&ctx.state.sandbox, id);
            let text = edit.text();
            let lines = logical_lines(text);
            let font_size = if bold { 14.0 } else { 13.0 };
            let line_h = 20.0;
            let cursor = edit.cursor().min(text.len());
            let caret_line_idx = TextAreaState::line_index(&lines, cursor).unwrap_or(0);

            let mut glyphs = Vec::new();
            let mut underline_rects = Vec::new();
            if text.is_empty() {
                glyphs.extend(ctx.canvas.shape(
                    "Type formatted release notes...",
                    Vec2::new(editor.origin.x, editor.origin.y + 2.0),
                    13.0,
                ));
            } else {
                for (idx, line) in lines.iter().enumerate() {
                    let y = editor.origin.y + 2.0 + idx as f32 * line_h;
                    if y + 14.0 > editor.max().y {
                        break;
                    }
                    let slice = &text[line.start..line.end];
                    if !slice.is_empty() {
                        let line_x = if italic {
                            editor.origin.x + 2.0
                        } else {
                            editor.origin.x
                        };
                        glyphs.extend(ctx.canvas.shape(slice, Vec2::new(line_x, y), font_size));
                        if underline && !disabled {
                            let w = caret_x(ctx.canvas.labels, slice, slice.len(), font_size)
                                .min(editor.size.x);
                            underline_rects.push(Rect::new(line_x, y + font_size + 1.0, w, 1.0));
                        }
                    }
                }
            }

            let mut editor_out = emit_rich_edit_box(node, &desc, state, &mut glyphs);
            for ul_r in underline_rects {
                editor_out
                    .primitives
                    .push(surface(ul_r, 0.0, Token::TEXT_PRIMARY, desc.z + 2));
            }
            if focused {
                if let Some(line) = lines.get(caret_line_idx) {
                    let slice = &text[line.start..line.end];
                    let rel = cursor.saturating_sub(line.start).min(slice.len());
                    let line_x = if italic {
                        editor.origin.x + 2.0
                    } else {
                        editor.origin.x
                    };
                    let cx = (line_x + caret_x(ctx.canvas.labels, slice, rel, font_size))
                        .clamp(editor.origin.x, (editor.max().x - 2.0).max(editor.origin.x));
                    let cy = (editor.origin.y + 2.0 + caret_line_idx as f32 * line_h)
                        .min((editor.max().y - line_h).max(editor.origin.y));
                    append_caret(&mut editor_out, cx, cy, line_h - 4.0, desc.z + 4);
                }
            }

            out.hit = editor_out.hit.clone();
            out.a11y = editor_out.a11y.clone();
            out.focusable = editor_out.focusable;
            out.append_child_primitives(editor_out);
            out
        }
        WidgetCatalogId::RichTextBlock => {
            let gap = ctx.knob(0).clamp(4.0, 16.0);
            let indent = ctx.knob(1).clamp(8.0, 32.0);
            let state = ctx.canvas.control_state(node, false, false);
            let mut desc = RichTextDesc::new(stage).with_label("Release Notes");
            desc.gap = gap;
            desc.indent = indent;
            let md = concat!(
                "# Unbound UI v2.4 Release Notes\n\n",
                "GPU-accelerated Fluent 2 widget kit with **SDF geometry** and `DirectWrite` shaping.\n\n",
                "## Highlights\n",
                "- Sub-pixel text & IME composition support\n",
                "- 120 FPS frame pacing with zero allocation hot path",
            );
            let document = parse_markdown(md);
            let heights: Vec<f32> = document
                .blocks
                .iter()
                .map(|b| match b.kind {
                    BlockKind::Heading(1) => 24.0,
                    BlockKind::Heading(_) => 20.0,
                    _ => 18.0,
                })
                .collect();
            let layout = desc.layout(&document, &heights);
            let mut glyphs = Vec::new();
            for (block, block_rect) in document.blocks.iter().zip(&layout) {
                if block_rect.origin.y + 14.0 > stage.max().y {
                    break;
                }
                let font_size = match block.kind {
                    BlockKind::Heading(1) => 16.0,
                    BlockKind::Heading(_) => 13.5,
                    _ => 12.0,
                };
                let prefix = if block.kind == BlockKind::Bullet {
                    "• "
                } else {
                    ""
                };
                let line = format!("{prefix}{}", block.text);
                glyphs.extend(ctx.canvas.shape(
                    &line,
                    Vec2::new(block_rect.origin.x, block_rect.origin.y + 2.0),
                    font_size,
                ));
            }
            emit_rich_text(node, &desc, &document, &layout, &glyphs, state)
        }
        WidgetCatalogId::RichTextLine => {
            let sample_idx = (ctx.knob(0).round().max(0.0) as usize) % 3;
            let font_size = ctx.knob(1).clamp(11.0, 18.0);
            let state = ctx.canvas.control_state(node, false, false);
            let base = TextStyle::monospace(font_size);
            let (line, spans): (&str, Vec<TextSpan>) = match sample_idx {
                1 => (
                    "let color = textureSample(u_atlas, s_linear, v_uv);",
                    vec![
                        TextSpan {
                            range: 0..3,
                            style: base.clone(),
                            color: Token::PRIMARY,
                            underline: false,
                            background: None,
                            link_id: None,
                        },
                        TextSpan {
                            range: 12..25,
                            style: base.clone(),
                            color: Token::SUCCESS,
                            underline: false,
                            background: Some(Token::CODE_BG),
                            link_id: None,
                        },
                    ],
                ),
                2 => (
                    "{\"fps\": 120, \"backend\": \"vulkan\"}",
                    vec![
                        TextSpan {
                            range: 1..6,
                            style: base.clone(),
                            color: Token::PRIMARY,
                            underline: false,
                            background: None,
                            link_id: None,
                        },
                        TextSpan {
                            range: 8..11,
                            style: base.clone(),
                            color: Token::WARNING,
                            underline: false,
                            background: Some(Token::CODE_BG),
                            link_id: None,
                        },
                        TextSpan {
                            range: 24..32,
                            style: base.clone(),
                            color: Token::SUCCESS,
                            underline: false,
                            background: None,
                            link_id: None,
                        },
                    ],
                ),
                _ => (
                    "let frame_budget_ms: f32 = 8.33;",
                    vec![
                        TextSpan {
                            range: 0..3,
                            style: base.clone(),
                            color: Token::PRIMARY,
                            underline: false,
                            background: None,
                            link_id: None,
                        },
                        TextSpan {
                            range: 21..24,
                            style: base.clone(),
                            color: Token::SUCCESS,
                            underline: false,
                            background: Some(Token::CODE_BG),
                            link_id: None,
                        },
                        TextSpan {
                            range: 27..31,
                            style: base.clone(),
                            color: Token::WARNING,
                            underline: false,
                            background: None,
                            link_id: None,
                        },
                    ],
                ),
            };
            let line_h = (font_size + 20.0).max(34.0).min(stage.size.y);
            let line_rect = Rect::new(stage.origin.x, stage.origin.y, stage.size.x, line_h);
            let desc = RichTextLineDesc::new(line_rect, line, spans)
                .with_base_style(base)
                .with_monospace(true);
            let raw_quads = ctx.canvas.shape(
                line,
                Vec2::new(
                    line_rect.origin.x + 10.0,
                    line_rect.origin.y + (line_h - font_size) * 0.5,
                ),
                font_size,
            );
            let colored: Vec<ColoredGlyphQuad> = raw_quads
                .into_iter()
                .enumerate()
                .map(|(idx, quad)| ColoredGlyphQuad {
                    quad,
                    color: desc.color_at(idx.min(line.len().saturating_sub(1))),
                })
                .collect();
            let decorations: Vec<SpanDecoration> = Vec::new();
            emit_rich_text_line(node, &desc, &colored, &decorations, state)
        }
        WidgetCatalogId::TagInput => {
            let max_tags = (ctx.knob(0).round().max(2.0) as usize).clamp(2, 8);
            let disabled = ctx.knob_on(1);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let tags = &ctx.state.sandbox.tag_input;
            let box_w = stage.size.x.min(460.0);
            // 与 state.rs 中 TagInput 点击命中测试使用完全一致的字符宽度估算，确保 × 按钮像素级对齐。
            let measure_tag = |tag: &str| tag.chars().count() as f32 * 7.2;
            let probe_desc = TagInputDesc::new(Rect::new(
                stage.origin.x,
                stage.origin.y,
                box_w,
                40.0_f32.min(stage.size.y),
            ));
            let probe_layout = layout_tags(&probe_desc, tags, measure_tag);
            let needed_h = (TAG_INSET * 2.0
                + probe_layout.lines as f32 * TAG_HEIGHT
                + probe_layout.lines.saturating_sub(1) as f32 * TAG_GAP)
                .max(40.0)
                .min(stage.size.y);
            let ctrl_rect = Rect::new(stage.origin.x, stage.origin.y, box_w, needed_h);
            ctx.state.sandbox.tag_input_stage_rect.set(Some(ctrl_rect));

            let mut desc = TagInputDesc::new(ctrl_rect);
            desc.max_tags = max_tags;
            desc.disabled = disabled;
            desc.placeholder = "Add tag (Enter or ,)...".to_owned();
            let layout = layout_tags(&desc, tags, measure_tag);

            let mut glyphs = Vec::new();
            for (idx, tag) in tags.tags().iter().enumerate() {
                if let Some(&chip_r) = layout.chips.get(idx) {
                    if chip_r.max().y <= ctrl_rect.max().y {
                        glyphs.extend(ctx.canvas.shape(
                            tag,
                            Vec2::new(
                                chip_r.origin.x + 8.0,
                                chip_r.origin.y + (chip_r.size.y - 12.0) * 0.5,
                            ),
                            12.0,
                        ));
                    }
                }
            }
            let inline_text = tags.input().text();
            if !inline_text.is_empty() {
                glyphs.extend(ctx.canvas.shape(
                    inline_text,
                    Vec2::new(
                        layout.input.origin.x + 2.0,
                        layout.input.origin.y + (layout.input.size.y - 12.5) * 0.5,
                    ),
                    12.5,
                ));
            } else if tags.tags().is_empty() {
                glyphs.extend(ctx.canvas.shape(
                    &desc.placeholder,
                    Vec2::new(
                        layout.input.origin.x + 2.0,
                        layout.input.origin.y + (layout.input.size.y - 12.5) * 0.5,
                    ),
                    12.5,
                ));
            }

            let mut out = emit_tag_input(node, &desc, tags, state, &layout, &mut glyphs);
            // `emit_tag_input` 仅在行内编辑器为空时绘制内置光标；非空键入态在此补充真实光标位置。
            if focused && !inline_text.is_empty() {
                let cx = (layout.input.origin.x
                    + 2.0
                    + caret_x(ctx.canvas.labels, inline_text, tags.input().cursor(), 12.5))
                .clamp(
                    layout.input.origin.x + 2.0,
                    (ctrl_rect.max().x - TAG_INSET).max(layout.input.origin.x + 2.0),
                );
                append_caret(
                    &mut out,
                    cx,
                    layout.input.origin.y + 4.0,
                    TAG_HEIGHT - 8.0,
                    desc.z + 2,
                );
            }
            out
        }
        WidgetCatalogId::PinInput => {
            let length = (ctx.knob(0).round().max(4.0) as usize).clamp(4, 6);
            let masked = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let pin_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage
                    .size
                    .x
                    .min(length as f32 * 44.0 + (length - 1) as f32 * 6.0),
                42.0_f32.min(stage.size.y),
            );
            let edit = resolve_edit_state(&ctx.state.sandbox, id);
            let digits: Vec<char> = edit
                .text()
                .chars()
                .filter(|c| !c.is_whitespace())
                .take(length)
                .collect();
            let filled = digits.len();
            let desc = PinInputDesc::new(pin_r, length, filled).with_masked(masked);
            let mut glyphs = Vec::new();
            if !masked {
                for (idx, digit) in digits.iter().enumerate() {
                    let cell = desc.cell_rect(idx);
                    let mut buf = [0u8; 4];
                    let s = digit.encode_utf8(&mut buf);
                    let (q, _) =
                        ctx.canvas
                            .layout_text(s, cell, 15.0, AlignX::Center, AlignY::Center);
                    glyphs.extend(q);
                }
            }
            let mut out = emit_pin_input(node, &desc, state, &glyphs);
            if focused {
                let active_idx = filled.min(length.saturating_sub(1));
                let cell = desc.cell_rect(active_idx);
                let cx = if filled < length {
                    cell.center().x
                } else {
                    (cell.max().x - 8.0).max(cell.center().x)
                };
                append_caret(
                    &mut out,
                    cx,
                    cell.origin.y + 9.0,
                    cell.size.y - 18.0,
                    desc.z + 4,
                );
            }
            out
        }
        WidgetCatalogId::HotkeyInput => {
            let recording_knob = ctx.knob_on(0);
            let conflict = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let recording = !disabled && (focused || recording_knob);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(320.0),
                36.0_f32.min(stage.size.y),
            );
            let chord = ctx.state.sandbox.hotkey_text.as_str();
            let mut desc = HotkeyInputDesc::new(ctrl_rect, chord);
            desc.recording = recording;
            desc.conflict = conflict;
            let display = if recording {
                if chord.is_empty() {
                    "Press shortcut...".to_owned()
                } else {
                    format!("{chord}  (listening...)")
                }
            } else {
                chord.to_owned()
            };
            let glyphs = ctx.canvas.shape(
                &display,
                Vec2::new(
                    ctrl_rect.origin.x + 12.0,
                    ctrl_rect.origin.y + (ctrl_rect.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            let mut text_ctx = ctx.canvas.text_ctx(1);
            emit_hotkey_input_with_text_ctx(node, &desc, state, &glyphs, Some(&mut text_ctx))
        }
        WidgetCatalogId::Cascader => {
            let paths = [
                "UI / Layout / Flex",
                "UI / Widgets / Table",
                "GPU / Vulkan / Pass",
            ];
            let idx = (ctx.knob(0).round().max(0.0) as usize) % paths.len();
            let path = paths[idx];
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(320.0),
                34.0_f32.min(stage.size.y),
            );
            let options = vec![
                CascaderOption::branch(
                    "ui",
                    "UI",
                    vec![
                        CascaderOption::branch(
                            "layout",
                            "Layout",
                            vec![
                                CascaderOption::leaf("flex", "Flex"),
                                CascaderOption::leaf("grid", "Grid"),
                            ],
                        ),
                        CascaderOption::branch(
                            "widgets",
                            "Widgets",
                            vec![
                                CascaderOption::leaf("table", "Table"),
                                CascaderOption::leaf("tree", "TreeView"),
                            ],
                        ),
                    ],
                ),
                CascaderOption::branch(
                    "gpu",
                    "GPU",
                    vec![CascaderOption::branch(
                        "vulkan",
                        "Vulkan",
                        vec![CascaderOption::leaf("pass", "Pass")],
                    )],
                ),
            ];
            let desc = CascaderDesc::new(ctrl_rect, options, vec![path.to_owned()]);
            let glyphs = ctx.canvas.shape(
                path,
                Vec2::new(
                    ctrl_rect.origin.x + 12.0,
                    ctrl_rect.origin.y + (ctrl_rect.size.y - 12.5) * 0.5,
                ),
                12.5,
            );
            emit_cascader(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Form => {
            let layout_mode = if ctx.knob(0).round().max(0.0) as usize == 1 {
                FormLayout::Horizontal
            } else {
                FormLayout::Vertical
            };
            let required = ctx.knob_on(1);
            let has_error = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, false, false);
            let desc = FormDesc::new(stage);
            let mut field_desc = FormFieldDesc::new("Display Name")
                .required(required)
                .help("Shown on commits and review comments");
            field_desc.layout = layout_mode;
            let fields = [FormField::new(1, field_desc)];
            let layouts = layout_form(&desc, &fields);
            let mut out = emit_form_root(stage, "Profile Settings");
            let label_text = if required {
                "Display Name *"
            } else {
                "Display Name"
            };
            let mut lbl_g = ctx.canvas.shape(
                label_text,
                Vec2::new(layouts[0].label.origin.x, layouts[0].label.origin.y + 4.0),
                13.0,
            );
            let input_r = Rect::new(
                layouts[0].input.origin.x,
                layouts[0].input.origin.y,
                layouts[0].input.size.x.min(300.0),
                layouts[0].input.size.y,
            );
            let input_val = if has_error { "" } else { "Ada Lovelace" };
            let input_desc = TextInputDesc::new(input_r)
                .with_placeholder("Enter display name...")
                .with_validation(if has_error {
                    ValidationState::Error
                } else {
                    ValidationState::None
                });
            let mut input_g = ctx.canvas.shape(
                if input_val.is_empty() {
                    "Enter display name..."
                } else {
                    input_val
                },
                Vec2::new(
                    input_r.origin.x + 10.0,
                    input_r.origin.y + (input_r.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            let edit_state = if input_val.is_empty() {
                TextEditState::new()
            } else {
                TextEditState::with_text(input_val)
            };
            let input_out = emit_text_input(
                node,
                &input_desc,
                state,
                &edit_state,
                &TextInputVisual::default(),
                &mut input_g,
            );
            let msg_text = if has_error {
                "Display name is required"
            } else {
                "Shown on commits and review comments"
            };
            let mut msg_g = ctx.canvas.shape(
                msg_text,
                Vec2::new(
                    layouts[0].message.origin.x,
                    layouts[0].message.origin.y + 2.0,
                ),
                11.5,
            );
            let label_out = emit_form_label(&fields[0], &layouts[0], &mut lbl_g);
            let msg_out = emit_form_message(
                &fields[0],
                &layouts[0],
                has_error.then_some(msg_text),
                &mut msg_g,
                10,
            );
            out.hit = input_out.hit.clone();
            out.a11y = input_out.a11y.clone();
            out.focusable = input_out.focusable;
            out.append_child_primitives(label_out);
            out.append_child_primitives(input_out);
            out.append_child_primitives(msg_out);
            out
        }
        WidgetCatalogId::SchemaForm => {
            let adaptive = ctx.knob_on(0);
            let budget = f64::from(ctx.knob(1));
            let auto_capture = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, false, false);
            let sf_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                stage.size.y.max(132.0),
            );
            let fields = vec![
                SchemaFieldSpec::new(
                    "shuangpin",
                    "Shuangpin scheme",
                    "Input",
                    SchemaFieldKind::Select {
                        options: vec!["Xiaohe".into(), "Ziranma".into(), "Microsoft".into()],
                    },
                    SchemaValue::EnumIndex(0),
                ),
                SchemaFieldSpec::new(
                    "auto_capture",
                    "Auto frame capture",
                    "Capture",
                    SchemaFieldKind::Switch,
                    SchemaValue::Bool(auto_capture),
                ),
                SchemaFieldSpec::new(
                    "frame_budget",
                    "Frame budget cap",
                    "Capture",
                    SchemaFieldKind::Number {
                        min: 1.0,
                        max: 33.3,
                        step: 0.1,
                        unit: "ms",
                    },
                    SchemaValue::Number(budget),
                )
                .enabled_when("auto_capture"),
            ];
            let desc =
                SchemaFormDesc::new(sf_r, fields.clone()).with_adaptive_label_column(adaptive);
            let mut sf_state = SchemaFormState::from_schema(&fields);
            sf_state.set("auto_capture", SchemaValue::Bool(auto_capture));
            sf_state.set("frame_budget", SchemaValue::Number(budget));
            let rows = desc.layout_rows();
            let mut glyphs = Vec::new();
            for (idx, row) in rows.iter().enumerate() {
                if row.control_rect.origin.y >= sf_r.max().y {
                    break;
                }
                let (lbl_q, _) = ctx.canvas.layout_text(
                    &row.display_label,
                    row.label_rect,
                    12.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                glyphs.extend(lbl_q);
                let val_txt = match idx {
                    0 => "Xiaohe".to_owned(),
                    1 => if auto_capture { "Enabled" } else { "Disabled" }.to_owned(),
                    _ => format!("{budget:.1} ms"),
                };
                let val_r = Rect::new(
                    row.control_rect.origin.x + 8.0,
                    row.control_rect.origin.y,
                    (row.control_rect.width() - 16.0).max(20.0),
                    row.control_rect.height(),
                );
                let (val_q, _) =
                    ctx.canvas
                        .layout_text(&val_txt, val_r, 12.0, AlignX::Start, AlignY::Center);
                glyphs.extend(val_q);
            }
            emit_schema_form(node, &desc, &sf_state, state, &glyphs)
        }
        WidgetCatalogId::Descriptions => {
            let cols = (ctx.knob(0).round().max(0.0) as usize + 1).clamp(1, 3);
            let radius = ctx.knob(1).clamp(0.0, 12.0);
            let state = ctx.canvas.control_state(node, false, false);
            let mut desc = DescriptionsDesc::new(stage, "Runtime Diagnostics")
                .columns(cols)
                .item("Engine", "Unbound UI")
                .item("Backend", "Vulkan 1.3")
                .item("Frame Pacing", "120 FPS")
                .item("Text Shaping", "DirectWrite")
                .item("Color Space", "sRGB / Linear")
                .item("Accessibility", "AccessKit");
            desc.radius = radius;
            let total_rows = desc.items.len().div_ceil(cols).max(1) as f32;
            let row_h =
                DESCRIPTION_ROW_HEIGHT.min(((stage.height() - 12.0) / total_rows).max(18.0));
            let col_w = (stage.width() / cols as f32).max(80.0);
            let mut glyphs = Vec::new();
            for (idx, item) in desc.items.iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let y = stage.origin.y + 8.0 + row as f32 * row_h;
                if y + 14.0 > stage.max().y {
                    break;
                }
                let text = format!("{}: {}", item.label, item.value);
                glyphs.extend(ctx.canvas.shape(
                    &text,
                    Vec2::new(stage.origin.x + 12.0 + col as f32 * col_w, y),
                    12.0,
                ));
            }
            emit_descriptions_with_glyphs(node, &desc, &DescriptionsState::new(), state, &glyphs)
        }
        WidgetCatalogId::PropertyGrid => {
            let collapsed = ctx.knob_on(0);
            let disabled = ctx.knob_on(1);
            let sel_row = ctx.state.sandbox.get_selected(id) % 4;
            let visible_val = !ctx.state.sandbox.get_toggle(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let desc = PropertyGridDesc::new(
                stage,
                vec![
                    PropertySection::new("Transform")
                        .with_row(PropertyDesc::new(
                            "Position X",
                            PropertyValue::Number(120.0),
                        ))
                        .with_row(PropertyDesc::new("Position Y", PropertyValue::Number(64.0)))
                        .with_row(PropertyDesc::new("Scale", PropertyValue::Number(1.25)))
                        .with_row(PropertyDesc::new(
                            "Visible",
                            PropertyValue::Bool(visible_val),
                        )),
                ],
            );
            let mut pg_state = PropertyGridState::new();
            pg_state.select(0, sel_row);
            if collapsed {
                pg_state.toggle_section(0);
            }
            let glyphs = ctx.canvas.shape(
                "Transform",
                Vec2::new(stage.origin.x + 12.0, stage.origin.y + 8.0),
                13.0,
            );
            let mut out = emit_property_grid(node, &desc, &pg_state, &glyphs, state);
            if !collapsed {
                let key_ink = if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                };
                let val_ink = if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                };
                let visible_str = if visible_val { "true" } else { "false" };
                for (idx, (k, v)) in [
                    ("Position X", "120.0 px"),
                    ("Position Y", "64.0 px"),
                    ("Scale", "1.25 x"),
                    ("Visible", visible_str),
                ]
                .iter()
                .enumerate()
                {
                    let ry = stage.origin.y + 38.0 + idx as f32 * 26.0;
                    if ry + 16.0 > stage.max().y {
                        break;
                    }
                    let row_r = Rect::new(
                        stage.origin.x + 8.0,
                        ry - 4.0,
                        (stage.size.x - 16.0).max(40.0),
                        24.0,
                    );
                    if idx == sel_row {
                        out.primitives
                            .push(surface(row_r, 4.0, Token::PRIMARY_SOFT, desc.z + 1));
                    }
                    let row_k = ctx
                        .canvas
                        .shape(k, Vec2::new(stage.origin.x + 16.0, ry), 12.0);
                    let row_v = ctx.canvas.shape(
                        v,
                        Vec2::new(stage.origin.x + stage.size.x * 0.52, ry),
                        12.0,
                    );
                    push_glyphs(
                        &row_k,
                        if idx == sel_row && !disabled {
                            Token::PRIMARY
                        } else {
                            key_ink
                        },
                        desc.z + 2,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                    push_glyphs(
                        &row_v,
                        val_ink,
                        desc.z + 2,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                    out.sub_hits
                        .push(HitRegion::new(ctx.part(10 + idx as u16), 0, 0, row_r));
                }
            }
            out
        }
        WidgetCatalogId::QueryBuilder => {
            let comb = if ctx.knob(0).round().max(0.0) as usize == 1 {
                QueryCombinator::Or
            } else {
                QueryCombinator::And
            };
            let rule_count = (ctx.knob(1).round().max(1.0) as usize).clamp(1, 3);
            let disabled = ctx.knob_on(2);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let all_rules = [
                QueryRule::new("asset_tag", "contains", "pbr_material"),
                QueryRule::new("vram_mb", "<=", "16.0"),
                QueryRule::new("visible", "==", "true"),
            ];
            let qb_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                (48.0 + rule_count as f32 * 34.0)
                    .min(stage.size.y)
                    .max(84.0),
            );
            let desc = QueryBuilderDesc::new(qb_r, comb, all_rules[..rule_count].to_vec());
            let comb_r = Rect::new(qb_r.origin.x + 12.0, qb_r.origin.y + 10.0, 56.0, 24.0);
            let comb_txt = match comb {
                QueryCombinator::And => "AND",
                QueryCombinator::Or => "OR",
            };
            let (mut glyphs, _) =
                ctx.canvas
                    .layout_text(comb_txt, comb_r, 11.5, AlignX::Center, AlignY::Center);
            for (idx, rule) in desc.rules.iter().enumerate() {
                let y = qb_r.origin.y + 42.0 + idx as f32 * 34.0;
                if y + 24.0 > qb_r.max().y {
                    break;
                }
                let row_r = Rect::new(qb_r.origin.x + 18.0, y, qb_r.size.x - 36.0, 28.0);
                let (field_q, _) =
                    ctx.canvas
                        .layout_text(&rule.field, row_r, 12.0, AlignX::Start, AlignY::Center);
                glyphs.extend(field_q);
                let op_r = Rect::new(qb_r.origin.x + 114.0, y + 4.0, 56.0, 20.0);
                let (op_q, _) = ctx.canvas.layout_text(
                    &rule.operator,
                    op_r,
                    11.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                glyphs.extend(op_q);
                let val_r = Rect::new(
                    qb_r.origin.x + 182.0,
                    y,
                    (qb_r.size.x - 196.0).max(40.0),
                    28.0,
                );
                let (val_q, _) =
                    ctx.canvas
                        .layout_text(&rule.value, val_r, 12.0, AlignX::Start, AlignY::Center);
                glyphs.extend(val_q);
            }
            emit_query_builder(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Transfer => {
            let all_items = [
                "Button",
                "TextBox",
                "ComboBox",
                "DatePicker",
                "DataGrid",
                "TreeView",
                "CommandBar",
            ];
            let target_count = (ctx.knob(0).round().max(0.0) as usize).min(5);
            let source_count = all_items.len().saturating_sub(target_count);
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let tr_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                stage.size.y.clamp(112.0, 180.0),
            );
            let desc = TransferDesc::new(tr_r, source_count, target_count);
            let (right_btn, left_btn) = desc.action_button_rects();
            let (mut glyphs, _) =
                ctx.canvas
                    .layout_text(">", right_btn, 12.0, AlignX::Center, AlignY::Center);
            let (left_q, _) =
                ctx.canvas
                    .layout_text("<", left_btn, 12.0, AlignX::Center, AlignY::Center);
            glyphs.extend(left_q);
            let src_label = format!("Available ({source_count})");
            let tgt_label = format!("Selected ({target_count})");
            let pad = 6.0;
            let mid_w = 28.0;
            let pane_w = ((tr_r.width() - pad * 4.0 - mid_w) * 0.5).max(40.0);
            let left_x = tr_r.origin.x + 14.0;
            let right_x = tr_r.origin.x + pad * 3.0 + pane_w + mid_w + 8.0;
            glyphs.extend(ctx.canvas.shape(
                &src_label,
                Vec2::new(left_x, tr_r.origin.y + 10.0),
                12.0,
            ));
            glyphs.extend(ctx.canvas.shape(
                &tgt_label,
                Vec2::new(right_x, tr_r.origin.y + 10.0),
                12.0,
            ));
            for (idx, item) in all_items.iter().take(source_count).enumerate() {
                let y = tr_r.origin.y + 32.0 + idx as f32 * 20.0;
                if y + 14.0 > tr_r.max().y - 6.0 {
                    break;
                }
                glyphs.extend(ctx.canvas.shape(item, Vec2::new(left_x + 4.0, y), 11.5));
            }
            for (idx, item) in all_items.iter().skip(source_count).enumerate() {
                let y = tr_r.origin.y + 32.0 + idx as f32 * 20.0;
                if y + 14.0 > tr_r.max().y - 6.0 {
                    break;
                }
                glyphs.extend(ctx.canvas.shape(item, Vec2::new(right_x + 4.0, y), 11.5));
            }
            emit_transfer(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::FileDrop => {
            let accept_multiple = ctx.knob_on(0);
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let drop_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                stage.size.y.min(136.0),
            );
            let mut desc = FileDropDesc::new(drop_r);
            desc.accept_multiple = accept_multiple;
            desc.disabled = disabled;
            let hint = if accept_multiple {
                "Drop .png, .svg, or .json files here — or click to browse"
            } else {
                "Drop a single asset file here — or click to browse"
            };
            let (mut glyphs, _) =
                ctx.canvas
                    .layout_text(hint, drop_r, 13.0, AlignX::Center, AlignY::Center);
            emit_file_drop(node, &desc, &FileDropState::new(), state, &mut glyphs)
        }
        WidgetCatalogId::TextBlock => {
            let font_size = ctx.knob(0).clamp(11.0, 24.0);
            let force_selected = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let mut state = ctx.canvas.control_state(node, disabled, force_selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let text = "Fluent 2 typography with DirectWrite sub-pixel antialiasing.";
            let desc = TextBlockDesc::new(stage, text).with_font_size(font_size);
            emit_text_block_with_shaper(node, &desc, state, |t, o, s| ctx.canvas.shape(t, o, s))
        }
        WidgetCatalogId::RichTextBlockOverflow => {
            let gap = ctx.knob(0).clamp(4.0, 24.0);
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let desc = RichTextBlockOverflowDesc::new(
                stage,
                "Primary column: Fluent 2 layout flow",
                "Overflow column: Continuation text",
            )
            .with_gap(gap);
            emit_rich_text_block_overflow_with_shaper(node, &desc, state, |t, o, s| {
                ctx.canvas.shape(t, o, s)
            })
        }
        WidgetCatalogId::MarkdownTextBlock => {
            let block_gap = ctx.knob(0).clamp(4.0, 16.0);
            let line_height = ctx.knob(1).clamp(16.0, 26.0);
            let indent = ctx.knob(2).clamp(8.0, 28.0);
            let state = ctx.canvas.control_state(node, false, false);
            let desc = MarkdownTextBlockDesc::new(stage)
                .with_block_gap(block_gap)
                .with_line_height(line_height)
                .with_indent(indent);
            let md_state = MarkdownTextBlockState::from_markdown(
                "# Architecture Overview\n\nBody text with **bold**, `inline code`, and [docs](https://unbound.dev).\n\n- Analytical SDF rendering\n- DirectWrite glyph shaping\n- Zero-allocation hit testing",
            );
            let layout = desc.layout(&md_state);
            let mut glyphs = Vec::new();
            for (block, block_rect) in md_state.blocks().iter().zip(&layout.block_rects) {
                if block_rect.origin.y + 12.0 >= stage.max().y {
                    break;
                }
                match block {
                    MarkdownBlock::Heading { level, inlines } => {
                        let txt: String = inlines.iter().map(|i| i.plain_text()).collect();
                        let size = if *level == 1 { 16.0 } else { 14.0 };
                        glyphs.extend(ctx.canvas.shape(&txt, block_rect.origin, size));
                    }
                    MarkdownBlock::Paragraph { inlines }
                    | MarkdownBlock::BlockQuote { inlines } => {
                        let txt: String = inlines.iter().map(|i| i.plain_text()).collect();
                        glyphs.extend(ctx.canvas.shape(&txt, block_rect.origin, 12.5));
                    }
                    MarkdownBlock::List {
                        ordered,
                        start,
                        items,
                    } => {
                        for (item_idx, item) in items.iter().enumerate() {
                            let y = block_rect.origin.y + item_idx as f32 * line_height;
                            if y + 12.0 > stage.max().y {
                                break;
                            }
                            let txt: String = item.iter().map(|i| i.plain_text()).collect();
                            let line = if *ordered {
                                format!("{}. {txt}", start.saturating_add(item_idx as u32))
                            } else {
                                format!("• {txt}")
                            };
                            glyphs.extend(ctx.canvas.shape(
                                &line,
                                Vec2::new(block_rect.origin.x, y),
                                12.0,
                            ));
                        }
                    }
                    MarkdownBlock::CodeBlock { code, .. } => {
                        for (line_idx, code_line) in code.lines().enumerate() {
                            let y = block_rect.origin.y + 6.0 + line_idx as f32 * line_height;
                            if y + 12.0 > stage.max().y {
                                break;
                            }
                            glyphs.extend(ctx.canvas.shape(
                                code_line,
                                Vec2::new(block_rect.origin.x + 8.0, y),
                                12.0,
                            ));
                        }
                    }
                    _ => {}
                }
            }
            emit_markdown_text_block(node, &desc, &md_state, state, &glyphs)
        }
        WidgetCatalogId::RichSuggestBox => {
            let prefixes = ["@", "#", "/"];
            let prefix = prefixes[(ctx.knob(0).round().max(0.0) as usize) % prefixes.len()];
            let show_popup = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(360.0),
                34.0_f32.min(stage.size.y),
            );
            let edit = resolve_edit_state(&ctx.state.sandbox, id);
            let text = edit.text();
            let placeholder = format!("Type {prefix} to mention...");
            let desc = RichSuggestBoxDesc::new(ctrl_rect, placeholder)
                .with_prefix(prefix)
                .with_text(text);
            let mut out = emit_rich_suggest_box_with_shaper(node, &desc, state, |t, o, s| {
                ctx.canvas.shape(t, o, s)
            });

            if focused {
                let max_x = (ctrl_rect.max().x - 12.0).max(ctrl_rect.origin.x + 10.0);
                let cx = (ctrl_rect.origin.x
                    + 10.0
                    + caret_x(ctx.canvas.labels, text, edit.cursor(), 13.0))
                .clamp(ctrl_rect.origin.x + 10.0, max_x);
                append_caret(
                    &mut out,
                    cx,
                    ctrl_rect.origin.y + 8.0,
                    ctrl_rect.size.y - 16.0,
                    715,
                );
            }

            // 命中前缀触发词或开启预览开关时，展示候选提及浮层。
            let trigger = extract_prefix_trigger(text, edit.cursor(), prefix);
            if !disabled && (show_popup || trigger.is_some()) && stage.size.y >= 110.0 {
                let pool: &[&str] = match prefix {
                    "#" => &["#release-v2", "#vulkan-backend", "#fluent-tokens"],
                    "/" => &["/assign", "/milestone", "/label"],
                    _ => &["@alex", "@maya", "@chen"],
                };
                let query = trigger.map_or("", |t| t.query);
                let matched: Vec<&str> = pool
                    .iter()
                    .copied()
                    .filter(|item| {
                        query.is_empty()
                            || item
                                .trim_start_matches(prefix)
                                .to_ascii_lowercase()
                                .contains(&query.to_ascii_lowercase())
                    })
                    .collect();
                if !matched.is_empty() {
                    let row_h = 24.0;
                    let popup_h = (matched.len() as f32 * row_h + 8.0)
                        .min((stage.max().y - ctrl_rect.max().y - 6.0).max(0.0));
                    if popup_h >= row_h {
                        let popup_r = Rect::new(
                            ctrl_rect.origin.x,
                            ctrl_rect.max().y + 4.0,
                            ctrl_rect.size.x.min(240.0),
                            popup_h,
                        );
                        out.primitives.push(outlined(
                            popup_r,
                            6.0,
                            Token::CARD_BG,
                            Token::CONTROL_STROKE,
                            1.0,
                            0.0,
                            720,
                        ));
                        for (idx, item) in matched.iter().enumerate() {
                            let row_r = Rect::new(
                                popup_r.origin.x + 8.0,
                                popup_r.origin.y + 4.0 + idx as f32 * row_h,
                                (popup_r.size.x - 16.0).max(20.0),
                                row_h,
                            );
                            if row_r.max().y > popup_r.max().y {
                                break;
                            }
                            if idx == 0 {
                                out.primitives.push(surface(
                                    Rect::new(
                                        popup_r.origin.x + 4.0,
                                        row_r.origin.y,
                                        popup_r.size.x - 8.0,
                                        row_h,
                                    ),
                                    4.0,
                                    Token::CONTROL_HOVER,
                                    721,
                                ));
                            }
                            let (q, _) = ctx.canvas.layout_text(
                                item,
                                row_r,
                                12.0,
                                AlignX::Start,
                                AlignY::Center,
                            );
                            push_glyphs(
                                &q,
                                Token::TEXT_PRIMARY,
                                722,
                                &mut out.primitives,
                                &mut out.payloads,
                            );
                        }
                    }
                }
            }
            out
        }
        WidgetCatalogId::HeaderedTextBlock => {
            let samples = [
                ("Maintainer", "Unbound UI Core Team"),
                ("License", "Apache-2.0 / MIT Dual-Licensed"),
                ("Renderer", "Vulkan 1.3 + DirectWrite SDF"),
            ];
            let (header, body) = samples[(ctx.knob(0).round().max(0.0) as usize) % samples.len()];
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(340.0),
                56.0_f32.min(stage.size.y),
            );
            let desc = HeaderedTextBlockDesc::new(ctrl_rect, header, body);
            emit_headered_text_block_with_shaper(node, &desc, state, |t, o, s| {
                ctx.canvas.shape(t, o, s)
            })
        }
        WidgetCatalogId::ExpressionNumberBox => {
            let unit = match ctx.knob(0).round().max(0.0) as usize {
                0 => " px",
                1 => " ms",
                _ => "",
            };
            let disabled = ctx.knob_on(1);
            let focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            state.focused = focused;
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(280.0),
                36.0_f32.min(stage.size.y),
            );
            let edit = resolve_edit_state(&ctx.state.sandbox, id);
            let expr = edit.text();
            let desc = ExpressionNumberBoxDesc::new(ctrl_rect, expr);
            let mut out = emit_expression_number_box_with_shaper(node, &desc, state, |t, o, s| {
                ctx.canvas.shape(t, o, s)
            });
            if focused {
                let max_x = (ctrl_rect.max().x - 68.0).max(ctrl_rect.origin.x + 10.0);
                let cx = (ctrl_rect.origin.x
                    + 10.0
                    + caret_x(ctx.canvas.labels, expr, edit.cursor(), 14.0))
                .clamp(ctrl_rect.origin.x + 10.0, max_x);
                append_caret(
                    &mut out,
                    cx,
                    ctrl_rect.origin.y + 8.0,
                    ctrl_rect.size.y - 16.0,
                    108,
                );
            }
            // 在输入框下方展示实时算术表达式求值结果（或语法错误提示）。
            if ctrl_rect.max().y + 24.0 <= stage.max().y {
                let (eval_text, eval_token) = match desc.evaluated() {
                    Some(v) => {
                        let formatted = if (v - v.round()).abs() < 1e-6 {
                            format!("= {:.0}{unit}", v.round())
                        } else {
                            format!("= {v:.2}{unit}")
                        };
                        (formatted, Token::TEXT_SECONDARY)
                    }
                    None => ("Invalid expression".to_owned(), Token::ERROR),
                };
                let eval_g = ctx.canvas.shape(
                    &eval_text,
                    Vec2::new(ctrl_rect.origin.x + 2.0, ctrl_rect.max().y + 8.0),
                    12.0,
                );
                push_glyphs(
                    &eval_g,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        eval_token
                    },
                    108,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }
        _ => return false,
    };

    ctx.canvas.widget_output(id, node, &output);
    true
}
