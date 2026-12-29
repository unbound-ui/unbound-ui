use accesskit::Role;
use unbound_math::{Rect, Vec2};
use unbound_theme::{SurfaceRole, SurfaceStyle, ThemeDensityPreset, ThemeKind};
use unbound_widgets::button::emit_button_with_defaults;
use unbound_widgets::canvas_toolbar::emit_canvas_toolbar_with_defaults;
use unbound_widgets::checkbox::emit_checkbox_with_defaults;
use unbound_widgets::containers::emit_card_with_defaults;
use unbound_widgets::floating_panel_frame::emit_floating_panel_frame_with_defaults;
use unbound_widgets::form::{
    FormDesc, emit_form_label_with_defaults, emit_form_message_with_defaults, layout_form,
};
use unbound_widgets::list_box::emit_list_box_with_defaults;
use unbound_widgets::progress::emit_progress_with_defaults;
use unbound_widgets::radio::emit_radio_with_defaults;
use unbound_widgets::segmented::emit_segmented_with_defaults;
use unbound_widgets::select::emit_select_with_defaults;
use unbound_widgets::slider::emit_slider_with_defaults;
use unbound_widgets::switch::emit_switch_with_defaults;
use unbound_widgets::text_input::emit_text_input_with_defaults;
use unbound_widgets::{
    ButtonDesc, ButtonVariant, CanvasTool, CanvasToolbarDesc, CanvasToolbarState, CardDesc,
    CardTokens, CheckState, CheckboxDesc, CheckboxTokens, FloatingPanelFrameDesc,
    FloatingPanelFrameState, FormField, FormFieldDesc, FormLayout, ListBoxDesc, ProgressDesc,
    ProgressState, RadioDesc, RadioTokens, SegmentedDesc, SelectDesc, SelectState, SliderDesc,
    SliderTokens, StylePatch, SurfaceChrome, SwitchDesc, SwitchTokens, TextEditState,
    TextInputDesc, TextInputVisual, WidgetCatalogId,
};

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};
use crate::demo_i18n::DemoLocaleExt as _;
use crate::theme::{
    ThemeMatrixSpec, is_l2_solid_downgraded, resolve_theme_matrix, surface_context_for_resolved,
    widget_style_defaults_for_resolved,
};

pub const THEME_LAB_INFO: PageInfo = PageInfo {
    title: "Theme Matrix Lab",
    short: "ThemeLab",
    description: "Inspect all four semantic surface roles, native standard controls and floating glass overlays side by side across Light, Dark, High Contrast and reduced transparency modes.",
    crates: &[
        "unbound-theme",
        "unbound-widgets",
        "unbound-app",
        "unbound-ui",
    ],
    keywords: "theme matrix surface role card panel overlay dialog floating glass toolbar high contrast transparency density dpi accent",
};

const MODE_OPTIONS: &[&str] = &["Follow", "Light", "Dark", "High Contrast"];
const DENSITY_OPTIONS: &[&str] = &["Compact", "Standard", "Comfortable"];
const ACCENT_OPTIONS: &[&str] = &["Default", "Teal", "Amber", "Rose"];
const DPI_OPTIONS: &[&str] = &["1.0x", "1.5x", "2.0x"];

pub const THEME_LAB_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Full-Framework Theme Matrix",
        "Live matrix combining Card, Panel, Overlay and Dialog surfaces, standard controls and floating glass overlays driven by a single resolved theme.",
        &["unbound-theme", "unbound-widgets", "unbound-app"],
        r#"let (resolved, _) = resolve_theme_file(&file, &theme_set, ctx);
let defaults = WidgetStyleDefaults::from_resolved_theme(&resolved);
let chrome = SurfaceChrome::panel(rect, z).resolve_surface(resolved.surface_for(SurfaceRole::Panel), surface_ctx);"#,
        "Every surface sample, native control and floating overlay publishes its accessible role and name, and immediately switches to solid high-contrast surfaces when transparency is disabled.",
        &[
            KnobSpec::segmented("Mode", MODE_OPTIONS, 0),
            KnobSpec::toggle("Transparency", true),
            KnobSpec::segmented("Density", DENSITY_OPTIONS, 1),
            KnobSpec::segmented("Accent", ACCENT_OPTIONS, 0),
            KnobSpec::segmented("DPI Preview", DPI_OPTIONS, 0),
        ],
        DemoKind::ThemeMatrix,
    )
    .with_height(620.0),
    ExampleDef::new(
        "Accessibility & Surface Parity Matrix",
        "Side-by-side verification of Light, Dark, High Contrast and opaque fallback states across all four surface roles and floating glass layers.",
        &["unbound-theme", "unbound-widgets"],
        r#"for (kind, transparency) in ThemeMatrixSpec::matrix_modes() {
    let resolved = resolve_theme_matrix(ThemeMatrixSpec::new(kind, transparency, 1.0));
    assert_eq!(is_l2_solid_downgraded(&resolved), !transparency || kind == ThemeKind::HighContrast);
}"#,
        "Each matrix cell announces its theme mode, transparency fallback state and surface readiness.",
        &[],
        DemoKind::ThemeMatrixTokens,
    )
    .with_height(260.0),
];

#[must_use]
pub fn matrix_spec_from_knobs(
    host_theme: ThemeKind,
    host_transparency: bool,
    knobs: &[f32],
) -> ThemeMatrixSpec {
    let mode_idx = knobs.first().copied().unwrap_or(0.0).round() as usize;
    let theme = match mode_idx {
        1 => ThemeKind::Light,
        2 => ThemeKind::Dark,
        3 => ThemeKind::HighContrast,
        _ => host_theme,
    };
    let transparency_knob = knobs.get(1).copied().unwrap_or(1.0) > 0.5;
    let transparency_enabled = transparency_knob && host_transparency;
    let density = match knobs.get(2).copied().unwrap_or(1.0).round() as usize {
        0 => ThemeDensityPreset::Compact,
        2 => ThemeDensityPreset::Comfortable,
        _ => ThemeDensityPreset::Standard,
    };
    let accent_srgb = match knobs.get(3).copied().unwrap_or(0.0).round() as usize {
        1 => Some([0.0, 148.0 / 255.0, 136.0 / 255.0, 1.0]),
        2 => Some([217.0 / 255.0, 119.0 / 255.0, 6.0 / 255.0, 1.0]),
        3 => Some([219.0 / 255.0, 39.0 / 255.0, 119.0 / 255.0, 1.0]),
        _ => None,
    };
    let dpi_scale = match knobs.get(4).copied().unwrap_or(0.0).round() as usize {
        1 => 1.5,
        2 => 2.0,
        _ => 1.0,
    };
    ThemeMatrixSpec::new(theme, transparency_enabled, dpi_scale)
        .with_density(density)
        .with_accent_srgb(accent_srgb)
}

pub fn theme_matrix(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let locale = ctx.state.locale;
    let spec = matrix_spec_from_knobs(
        ctx.state.theme,
        ctx.state.system_transparency_enabled,
        ctx.knobs,
    );
    let resolved = resolve_theme_matrix(spec);
    let defaults = widget_style_defaults_for_resolved(&resolved);
    let surface_ctx = surface_context_for_resolved(&resolved, spec);
    let solid_downgraded = is_l2_solid_downgraded(&resolved);

    let pad = 12.0;
    let inner = Rect::new(
        rect.origin.x + pad,
        rect.origin.y + pad,
        (rect.size.x - pad * 2.0).max(320.0),
        (rect.size.y - pad * 2.0).max(400.0),
    );

    let status_h = 34.0;
    let status_rect = Rect::new(inner.origin.x, inner.origin.y, inner.size.x, status_h);
    draw_status_strip(
        ctx,
        status_rect,
        spec,
        solid_downgraded,
        resolved.density.control_height,
    );

    let roles_y = status_rect.max().y + 10.0;
    let roles_h = 84.0;
    let roles_rect = Rect::new(inner.origin.x, roles_y, inner.size.x, roles_h);
    draw_surface_roles_row(ctx, roles_rect, &resolved, surface_ctx);

    let body_y = roles_rect.max().y + 12.0;
    let body_h = (inner.max().y - body_y).max(260.0);
    let col_gap = 12.0;
    let left_w = ((inner.size.x - col_gap * 2.0) * 0.34).max(200.0);
    let mid_w = ((inner.size.x - col_gap * 2.0) * 0.34).max(200.0);
    let right_w = (inner.size.x - left_w - mid_w - col_gap * 2.0).max(220.0);

    let left_rect = Rect::new(inner.origin.x, body_y, left_w, body_h);
    let mid_rect = Rect::new(left_rect.max().x + col_gap, body_y, mid_w, body_h);
    let right_rect = Rect::new(mid_rect.max().x + col_gap, body_y, right_w, body_h);

    draw_native_controls_column(ctx, left_rect, &defaults);
    draw_form_and_data_column(ctx, mid_rect, &defaults);
    draw_floating_glass_column(ctx, right_rect, &resolved, surface_ctx, &defaults);

    let summary_label = if locale.is_zh() {
        "全框架主题矩阵画布"
    } else {
        "Full-framework theme matrix stage"
    };
    ctx.control(
        1,
        status_rect,
        Role::Region,
        summary_label,
        solid_downgraded,
    );
}

fn draw_status_strip(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    spec: ThemeMatrixSpec,
    solid_downgraded: bool,
    control_height: f32,
) {
    let locale = ctx.state.locale;
    let palette = *ctx.canvas.palette;
    ctx.canvas
        .rect(rect, 8.0, palette.card_bg, palette.border, 1.0, 0.0);

    let mode_text = match spec.theme {
        ThemeKind::Light => locale.demo_pick("Light", "浅色"),
        ThemeKind::Dark => locale.demo_pick("Dark", "深色"),
        ThemeKind::HighContrast => locale.demo_pick("High Contrast", "高对比度"),
    };
    let fallback_text = if solid_downgraded {
        locale.demo_pick("Solid Fallback Active", "已启用实色保护降级")
    } else {
        locale.demo_pick("Glass Transparency Active", "透光玻璃已启用")
    };
    let line = if locale.is_zh() {
        format!(
            "主题：{mode_text}  ·  表面：{fallback_text}  ·  控件高度：{control_height:.0}px  ·  缩放：{:.1}x",
            spec.dpi_scale
        )
    } else {
        format!(
            "Theme: {mode_text}  ·  Surface: {fallback_text}  ·  Control Height: {control_height:.0}px  ·  Scale: {:.1}x",
            spec.dpi_scale
        )
    };
    ctx.canvas.text(
        &line,
        Rect::new(
            rect.origin.x + 12.0,
            rect.origin.y,
            rect.size.x - 24.0,
            rect.size.y,
        ),
        12.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
}

fn draw_surface_roles_row(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    resolved: &unbound_theme::ResolvedTheme,
    surface_ctx: unbound_widgets::SurfaceContext,
) {
    let locale = ctx.state.locale;
    let palette = *ctx.canvas.palette;
    let gap = 10.0;
    let count = SurfaceRole::ALL.len() as f32;
    let cell_w = ((rect.size.x - gap * (count - 1.0)) / count).max(110.0);

    for (idx, role) in SurfaceRole::ALL.into_iter().enumerate() {
        let x = rect.origin.x + idx as f32 * (cell_w + gap);
        let cell = Rect::new(x, rect.origin.y, cell_w, rect.size.y);
        let z = ctx.canvas.next_z();
        let chrome = SurfaceChrome::new(role, cell, z).with_radius(8.0);
        ctx.canvas.surface_chrome_with_context(chrome, surface_ctx);

        let surface = resolved.surface_for(role);
        let title = match role {
            SurfaceRole::Card => locale.demo_pick("Card Surface", "卡片表面"),
            SurfaceRole::Panel => locale.demo_pick("Panel Surface", "面板表面"),
            SurfaceRole::Overlay => locale.demo_pick("Overlay Surface", "浮层表面"),
            SurfaceRole::Dialog => locale.demo_pick("Dialog Surface", "对话框表面"),
        };
        let style_name = match surface.effective_style {
            SurfaceStyle::Acrylic => locale.demo_pick("Acrylic", "亚克力"),
            SurfaceStyle::Solid => locale.demo_pick("Solid", "实色"),
            SurfaceStyle::Translucent => locale.demo_pick("Translucent", "半透明"),
            SurfaceStyle::Flat => locale.demo_pick("Flat", "扁平"),
        };
        let meta = if locale.is_zh() {
            format!(
                "{style_name} · 不透明度 {:.0}% · 模糊 {:.0}px",
                surface.fill_opacity * 100.0,
                surface.blur_radius
            )
        } else {
            format!(
                "{style_name} · alpha {:.0}% · blur {:.0}px",
                surface.fill_opacity * 100.0,
                surface.blur_radius
            )
        };
        ctx.canvas.text(
            title,
            Rect::new(
                cell.origin.x + 10.0,
                cell.origin.y + 12.0,
                cell.size.x - 20.0,
                22.0,
            ),
            13.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            &meta,
            Rect::new(
                cell.origin.x + 10.0,
                cell.origin.y + 42.0,
                cell.size.x - 20.0,
                22.0,
            ),
            11.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.control(
            10 + idx as u16,
            cell,
            Role::Group,
            title,
            surface.effective_style == SurfaceStyle::Solid,
        );
    }
}

fn draw_native_controls_column(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    defaults: &unbound_widgets::WidgetStyleDefaults,
) {
    let locale = ctx.state.locale;
    let palette = *ctx.canvas.palette;
    let card_z = ctx.canvas.next_z();
    let mut card_desc = CardDesc::new(rect);
    card_desc.elevation = 1;
    card_desc.z = card_z;
    let card_out = emit_card_with_defaults(&card_desc, CardTokens::standard(), Some(defaults));
    ctx.canvas.control_output(ctx.part(20), &card_out);

    let pad = 12.0;
    let inner_x = rect.origin.x + pad;
    let inner_w = (rect.size.x - pad * 2.0).max(160.0);
    let mut y = rect.origin.y + pad;

    let heading = locale.demo_pick("Native Controls", "原生基础控件");
    ctx.canvas.text(
        heading,
        Rect::new(inner_x, y, inner_w, 20.0),
        13.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    y += 28.0;

    let btn_gap = 8.0;
    let btn_w = ((inner_w - btn_gap * 2.0) / 3.0).max(56.0);
    let btn_specs = [
        (
            21u16,
            ButtonVariant::Primary,
            locale.demo_pick("Primary", "主要"),
        ),
        (
            22u16,
            ButtonVariant::Secondary,
            locale.demo_pick("Standard", "标准"),
        ),
        (
            23u16,
            ButtonVariant::Subtle,
            locale.demo_pick("Subtle", "轻量"),
        ),
    ];
    for (idx, (part, variant, label)) in btn_specs.into_iter().enumerate() {
        let btn_rect = Rect::new(inner_x + idx as f32 * (btn_w + btn_gap), y, btn_w, 32.0);
        let node = ctx.control(part, btn_rect, Role::Button, label, idx == 0);
        let state = ctx.canvas.control_state(node, false, idx == 0);
        let mut glyphs = ctx.canvas.shape(
            label,
            Vec2::new(btn_rect.origin.x + 10.0, btn_rect.origin.y + 8.0),
            12.0,
        );
        let mut desc = ButtonDesc::new(btn_rect, label).with_variant(variant);
        desc.z = ctx.canvas.next_z();
        let out = emit_button_with_defaults(node, &desc, state, &mut glyphs, Some(defaults));
        ctx.canvas
            .widget_output(WidgetCatalogId::Button, node, &out);
    }
    y += 44.0;

    let check_rect = Rect::new(inner_x, y, inner_w, 24.0);
    let check_label = locale.demo_pick("Sync theme tokens", "同步主题令牌");
    let check_node = ctx.control(24, check_rect, Role::CheckBox, check_label, true);
    let check_state = ctx.canvas.control_state(check_node, false, true);
    let check_glyphs = ctx.canvas.shape(
        check_label,
        Vec2::new(check_rect.origin.x + 28.0, check_rect.origin.y + 4.0),
        12.0,
    );
    let mut check_desc = CheckboxDesc::new(check_rect, check_label);
    check_desc.state = CheckState::Checked;
    check_desc.z = ctx.canvas.next_z();
    let check_out = emit_checkbox_with_defaults(
        check_node,
        &check_desc,
        check_state,
        &[],
        &check_glyphs,
        CheckboxTokens::standard(),
        Some(defaults),
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::CheckBox, check_node, &check_out);
    y += 32.0;

    let switch_rect = Rect::new(inner_x, y, inner_w, 24.0);
    let switch_label = locale.demo_pick("Live glass preview", "实时玻璃预览");
    let switch_node = ctx.control(25, switch_rect, Role::Switch, switch_label, true);
    let switch_state = ctx.canvas.control_state(switch_node, false, true);
    let switch_glyphs = ctx.canvas.shape(
        switch_label,
        Vec2::new(switch_rect.origin.x + 52.0, switch_rect.origin.y + 4.0),
        12.0,
    );
    let mut switch_desc = SwitchDesc::new(switch_rect, switch_label);
    switch_desc.on = true;
    switch_desc.z = ctx.canvas.next_z();
    let switch_out = emit_switch_with_defaults(
        switch_node,
        &switch_desc,
        switch_state,
        &switch_glyphs,
        SwitchTokens::standard(),
        Some(defaults),
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::ToggleSwitch, switch_node, &switch_out);
    y += 32.0;

    let radio_rect = Rect::new(inner_x, y, inner_w, 24.0);
    let radio_label = locale.demo_pick("Unified palette", "统一调色盘");
    let radio_node = ctx.control(26, radio_rect, Role::RadioButton, radio_label, true);
    let radio_state = ctx.canvas.control_state(radio_node, false, true);
    let radio_glyphs = ctx.canvas.shape(
        radio_label,
        Vec2::new(radio_rect.origin.x + 28.0, radio_rect.origin.y + 4.0),
        12.0,
    );
    let mut radio_desc = RadioDesc::new(radio_rect, radio_label);
    radio_desc.selected = true;
    radio_desc.z = ctx.canvas.next_z();
    let radio_out = emit_radio_with_defaults(
        radio_node,
        &radio_desc,
        radio_state,
        &radio_glyphs,
        RadioTokens::standard(),
        Some(defaults),
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::RadioButton, radio_node, &radio_out);
    y += 34.0;

    let seg_rect = Rect::new(inner_x, y, inner_w, 32.0);
    let seg_labels = [
        locale.demo_pick("Day", "日间"),
        locale.demo_pick("Night", "夜间"),
        locale.demo_pick("Auto", "自动"),
    ];
    let seg_node = ctx.control(27, seg_rect, Role::TabList, "Mode tabs", true);
    let seg_state = ctx.canvas.control_state(seg_node, false, true);
    let mut seg_desc = SegmentedDesc::new(seg_rect, &seg_labels);
    seg_desc.selected = 1;
    seg_desc.z = ctx.canvas.next_z();
    let seg_out = emit_segmented_with_defaults(seg_node, &seg_desc, seg_state, Some(defaults));
    ctx.canvas.control_output(seg_node, &seg_out);
    y += 42.0;

    let slider_rect = Rect::new(inner_x, y, inner_w, 28.0);
    let slider_label = locale.demo_pick("Contrast", "对比度");
    let slider_node = ctx.control(28, slider_rect, Role::Slider, slider_label, false);
    let slider_state = ctx.canvas.control_state(slider_node, false, false);
    let slider_glyphs = ctx.canvas.shape(
        slider_label,
        Vec2::new(slider_rect.origin.x, slider_rect.origin.y - 2.0),
        11.0,
    );
    let mut slider_desc = SliderDesc::new(slider_rect, slider_label, 72.0, 0.0, 100.0);
    slider_desc.z = ctx.canvas.next_z();
    let slider_out = emit_slider_with_defaults(
        slider_node,
        &slider_desc,
        slider_state,
        &slider_glyphs,
        SliderTokens::standard(),
        Some(defaults),
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::Slider, slider_node, &slider_out);
    y += 38.0;

    let progress_rect = Rect::new(inner_x, y, inner_w, 12.0);
    let mut prog_desc = ProgressDesc::new(progress_rect);
    prog_desc.value = Some(0.68);
    prog_desc.z = ctx.canvas.next_z();
    let prog_out =
        emit_progress_with_defaults(&prog_desc, &ProgressState::default(), Some(defaults));
    ctx.canvas
        .widget_output(WidgetCatalogId::ProgressBar, ctx.part(29), &prog_out);
}

fn draw_form_and_data_column(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    defaults: &unbound_widgets::WidgetStyleDefaults,
) {
    let locale = ctx.state.locale;
    let palette = *ctx.canvas.palette;
    let card_z = ctx.canvas.next_z();
    let mut card_desc = CardDesc::new(rect);
    card_desc.elevation = 1;
    card_desc.z = card_z;
    let card_out = emit_card_with_defaults(&card_desc, CardTokens::standard(), Some(defaults));
    ctx.canvas.control_output(ctx.part(30), &card_out);

    let pad = 12.0;
    let inner_x = rect.origin.x + pad;
    let inner_w = (rect.size.x - pad * 2.0).max(160.0);
    let mut y = rect.origin.y + pad;

    let heading = locale.demo_pick("Form, Lists & Navigation", "表单、列表与导航");
    ctx.canvas.text(
        heading,
        Rect::new(inner_x, y, inner_w, 20.0),
        13.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    y += 26.0;

    let field_label = locale.demo_pick("Workspace Name", "工作区名称");
    let field_help = locale.demo_pick("Applies instantly across surfaces", "即时同步至所有表面");
    let field = FormField::new(
        ctx.part(31),
        FormFieldDesc {
            label: field_label.to_owned(),
            required: true,
            help: field_help.to_owned(),
            layout: FormLayout::Vertical,
            input_height: 32.0,
            style_patch: StylePatch::EMPTY,
        },
    );
    let field_rect = Rect::new(inner_x, y, inner_w, 72.0);
    let field_layouts = layout_form(&FormDesc::new(field_rect), std::slice::from_ref(&field));
    let field_layout = field_layouts[0];
    let mut lbl_glyphs = ctx.canvas.shape(
        field_label,
        Vec2::new(
            field_layout.label.origin.x,
            field_layout.label.origin.y + 2.0,
        ),
        12.0,
    );
    let lbl_out =
        emit_form_label_with_defaults(&field, &field_layout, &mut lbl_glyphs, Some(defaults));
    ctx.canvas.control_output(ctx.part(31), &lbl_out);

    let input_node = ctx.control(32, field_layout.input, Role::TextInput, field_label, false);
    let input_state = ctx.canvas.control_state(input_node, false, false);
    let sample_text = locale.demo_pick("Unbound Studio", "Unbound 工作台");
    let edit_state = TextEditState::with_text(sample_text);
    let mut input_glyphs = ctx.canvas.shape(
        sample_text,
        Vec2::new(
            field_layout.input.origin.x + 10.0,
            field_layout.input.origin.y + 8.0,
        ),
        12.5,
    );
    let mut input_desc = TextInputDesc::new(field_layout.input);
    input_desc.z = ctx.canvas.next_z();
    let input_out = emit_text_input_with_defaults(
        input_node,
        &input_desc,
        input_state,
        &edit_state,
        &TextInputVisual::default(),
        &mut input_glyphs,
        Some(defaults),
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::TextBox, input_node, &input_out);

    let mut help_glyphs = ctx.canvas.shape(
        field_help,
        Vec2::new(
            field_layout.message.origin.x,
            field_layout.message.origin.y + 2.0,
        ),
        11.0,
    );
    let msg_out = emit_form_message_with_defaults(
        &field,
        &field_layout,
        None,
        &mut help_glyphs,
        ctx.canvas.next_z(),
        Some(defaults),
    );
    ctx.canvas.control_output(ctx.part(33), &msg_out);
    y += 80.0;

    let select_rect = Rect::new(inner_x, y, inner_w, 32.0);
    let select_label = locale.demo_pick("Preset", "预设");
    let select_node = ctx.control(34, select_rect, Role::ComboBox, select_label, false);
    let select_state_ctrl = ctx.canvas.control_state(select_node, false, false);
    let selected_text = locale.demo_pick("Balanced Glass", "均衡玻璃");
    let select_glyphs = ctx.canvas.shape(
        selected_text,
        Vec2::new(select_rect.origin.x + 10.0, select_rect.origin.y + 8.0),
        12.0,
    );
    let mut select_desc = SelectDesc::new(
        select_rect,
        vec![
            selected_text.to_owned(),
            locale.demo_pick("Solid Crisp", "清晰实色").to_owned(),
        ],
    );
    select_desc.label = select_label.to_owned();
    select_desc.z = ctx.canvas.next_z();
    let select_state = SelectState {
        selected: Some(0),
        ..SelectState::default()
    };
    let select_out = emit_select_with_defaults(
        select_node,
        &select_desc,
        &select_state,
        select_state_ctrl,
        &select_glyphs,
        Some(defaults),
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::ComboBox, select_node, &select_out);
    y += 42.0;

    let list_h = (rect.max().y - y - 12.0).clamp(84.0, 140.0);
    let list_rect = Rect::new(inner_x, y, inner_w, list_h);
    let list_items = vec![
        locale
            .demo_pick("Navigation & Tabs", "导航与标签页")
            .to_owned(),
        locale
            .demo_pick("Dialog & Flyout", "对话框与浮层")
            .to_owned(),
        locale
            .demo_pick("Floating Toolbar", "悬浮工具栏")
            .to_owned(),
    ];
    let list_node = ctx.control(
        35,
        list_rect,
        Role::ListBox,
        locale.demo_pick("Surface checklist", "表面检查列表"),
        false,
    );
    let list_ctrl = ctx.canvas.control_state(list_node, false, false);
    let mut list_glyphs = Vec::new();
    for (idx, item) in list_items.iter().enumerate() {
        let row_y = list_rect.origin.y + idx as f32 * 28.0 + 6.0;
        list_glyphs.extend(ctx.canvas.shape(
            item,
            Vec2::new(list_rect.origin.x + 10.0, row_y),
            12.0,
        ));
    }
    let mut list_desc = ListBoxDesc::new(list_rect, list_items);
    list_desc.row_height = 28.0;
    list_desc.selected = Some(0);
    list_desc.z = ctx.canvas.next_z();
    let list_out = emit_list_box_with_defaults(
        list_node,
        &list_desc,
        list_ctrl,
        &mut list_glyphs,
        Some(defaults),
    );
    ctx.canvas
        .widget_output(WidgetCatalogId::ListView, list_node, &list_out);
}

fn draw_floating_glass_column(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    resolved: &unbound_theme::ResolvedTheme,
    surface_ctx: unbound_widgets::SurfaceContext,
    defaults: &unbound_widgets::WidgetStyleDefaults,
) {
    let locale = ctx.state.locale;
    let palette = *ctx.canvas.palette;
    let bg_z = ctx.canvas.next_z();
    let bg_chrome = SurfaceChrome::panel(rect, bg_z).with_radius(10.0);
    ctx.canvas
        .surface_chrome_with_context(bg_chrome, surface_ctx);

    let pad = 12.0;
    let inner = Rect::new(
        rect.origin.x + pad,
        rect.origin.y + pad,
        (rect.size.x - pad * 2.0).max(180.0),
        (rect.size.y - pad * 2.0).max(200.0),
    );
    ctx.canvas.text(
        locale.demo_pick("Floating Glass Overlays", "悬浮玻璃组件联动"),
        Rect::new(inner.origin.x, inner.origin.y, inner.size.x, 20.0),
        13.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    let panel_rect = Rect::new(
        inner.origin.x,
        inner.origin.y + 28.0,
        inner.size.x,
        (inner.size.y - 108.0).clamp(120.0, 210.0),
    );
    let panel_node = ctx.part(40);
    let mut panel_desc = FloatingPanelFrameDesc::new(locale.demo_pick("Inspector", "属性检查器"))
        .with_badge(locale.demo_pick("Live", "实时"))
        .with_close_label(locale.demo_pick("Close", "关闭"));
    panel_desc.metrics = resolved.metrics;
    panel_desc.header_height = resolved.metrics.cluster_h;
    panel_desc.section_gap = resolved.metrics.section_gap;
    panel_desc.z = ctx.canvas.next_z();
    panel_desc.floating_surface = Some(unbound_widgets::FloatingSurfaceSpec::Resolved(
        resolved.surface,
    ));

    let mut panel_state = FloatingPanelFrameState::new();
    panel_state.open = true;
    let panel_out = {
        let mut text_ctx = ctx.canvas.text_ctx(0);
        emit_floating_panel_frame_with_defaults(
            panel_node,
            panel_rect,
            &panel_desc,
            &panel_state,
            &mut text_ctx,
            defaults,
        )
    };
    ctx.canvas.control_output(panel_node, &panel_out);

    let body_top = panel_rect.origin.y + panel_desc.header_height + 10.0;
    let body_text = if locale.is_zh() {
        format!(
            "圆角 {:.0}px · 边框 {:.1}px · 模糊 {:.0}px",
            resolved.metrics.panel_outer_radius,
            resolved.surface.border_width,
            resolved.surface.blur_radius
        )
    } else {
        format!(
            "Radius {:.0}px · Border {:.1}px · Blur {:.0}px",
            resolved.metrics.panel_outer_radius,
            resolved.surface.border_width,
            resolved.surface.blur_radius
        )
    };
    ctx.canvas.text(
        &body_text,
        Rect::new(
            panel_rect.origin.x + 12.0,
            body_top,
            panel_rect.size.x - 24.0,
            22.0,
        ),
        11.5,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let dialog_preview = Rect::new(
        panel_rect.origin.x + 12.0,
        body_top + 28.0,
        panel_rect.size.x - 24.0,
        44.0,
    );
    let dlg_z = ctx.canvas.next_z();
    ctx.canvas.surface_chrome_with_context(
        SurfaceChrome::dialog(dialog_preview, dlg_z).with_radius(8.0),
        surface_ctx,
    );
    ctx.canvas.text(
        locale.demo_pick(
            "Dialog surface synced with floating frame",
            "对话框表面与悬浮框同源同步",
        ),
        Rect::new(
            dialog_preview.origin.x + 10.0,
            dialog_preview.origin.y,
            dialog_preview.size.x - 20.0,
            dialog_preview.size.y,
        ),
        11.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    let toolbar_viewport = Rect::new(
        inner.origin.x,
        (inner.max().y - 68.0).max(panel_rect.max().y + 8.0),
        inner.size.x,
        68.0,
    );
    let toolbar_desc = CanvasToolbarDesc::new(toolbar_viewport)
        .with_metrics(resolved.metrics)
        .with_floating_surface(resolved.surface);
    let toolbar_state = CanvasToolbarState {
        active: CanvasTool::Select,
        zoom: 1.0,
    };
    let toolbar_node = ctx.control(
        41,
        toolbar_desc.rect(),
        Role::Toolbar,
        locale.demo_pick("Floating canvas toolbar", "悬浮画布工具栏"),
        true,
    );
    let toolbar_ctrl = ctx.canvas.control_state(toolbar_node, false, true);
    let toolbar_out = emit_canvas_toolbar_with_defaults(
        toolbar_node,
        &toolbar_desc,
        &toolbar_state,
        &[],
        toolbar_ctrl,
        defaults,
    );
    ctx.canvas.control_output(toolbar_node, &toolbar_out.output);
    if let Some(backdrop) = toolbar_out.backdrop {
        ctx.canvas.scene.backdrops.push(backdrop);
    }
}

pub fn theme_matrix_tokens(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let locale = ctx.state.locale;
    let palette = *ctx.canvas.palette;
    let pad = 12.0;
    let gap = 10.0;
    let modes = ThemeMatrixSpec::matrix_modes();
    let cell_w = ((rect.size.x - pad * 2.0 - gap * 3.0) / 4.0).max(120.0);
    let cell_h = (rect.size.y - pad * 2.0).max(160.0);

    for (idx, (kind, transparency)) in modes.into_iter().enumerate() {
        let spec = ThemeMatrixSpec::new(kind, transparency, 1.0);
        let resolved = resolve_theme_matrix(spec);
        let downgraded = is_l2_solid_downgraded(&resolved);
        let cell = Rect::new(
            rect.origin.x + pad + idx as f32 * (cell_w + gap),
            rect.origin.y + pad,
            cell_w,
            cell_h,
        );
        let surface_ctx = surface_context_for_resolved(&resolved, spec);
        let z = ctx.canvas.next_z();
        ctx.canvas.surface_chrome_with_context(
            SurfaceChrome::card(cell, z).with_radius(8.0),
            surface_ctx,
        );

        let title = match (kind, transparency) {
            (ThemeKind::Light, true) => locale.demo_pick("Light", "浅色"),
            (ThemeKind::Dark, true) => locale.demo_pick("Dark", "深色"),
            (ThemeKind::HighContrast, _) => locale.demo_pick("High Contrast", "高对比度"),
            (_, false) => locale.demo_pick("Opaque Fallback", "关闭透明降级"),
        };
        let badge = if downgraded {
            locale.demo_pick("Solid Fallback", "实色降级")
        } else {
            locale.demo_pick("Glass Enabled", "玻璃透光")
        };
        let overlay = resolved.surface_for(SurfaceRole::Overlay);
        let details = if locale.is_zh() {
            format!(
                "浮层不透明度 {:.0}%\n模糊半径 {:.0}px\n状态：{badge}",
                overlay.fill_opacity * 100.0,
                overlay.blur_radius
            )
        } else {
            format!(
                "Overlay alpha {:.0}%\nBlur {:.0}px\nState: {badge}",
                overlay.fill_opacity * 100.0,
                overlay.blur_radius
            )
        };
        ctx.canvas.text(
            title,
            Rect::new(
                cell.origin.x + 12.0,
                cell.origin.y + 14.0,
                cell.size.x - 24.0,
                22.0,
            ),
            13.5,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text_wrapped(
            &details,
            Rect::new(
                cell.origin.x + 12.0,
                cell.origin.y + 44.0,
                cell.size.x - 24.0,
                cell.size.y - 68.0,
            ),
            11.5,
            palette.text_muted,
        );

        let lut_len = resolved.to_lut().bytes().len();
        let footer = if locale.is_zh() {
            format!("查找表 {lut_len} B · 有效")
        } else {
            format!("LUT {lut_len} B · Valid")
        };
        ctx.canvas.text(
            &footer,
            Rect::new(
                cell.origin.x + 12.0,
                cell.max().y - 28.0,
                cell.size.x - 24.0,
                18.0,
            ),
            10.5,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.control(50 + idx as u16, cell, Role::Group, title, downgraded);
    }
}
