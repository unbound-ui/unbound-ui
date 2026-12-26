use accesskit::Role;
use unbound_input::CursorKind;
use unbound_input::{HitLayer, HitRegion};
use unbound_math::Rect;
use unbound_theme::Token;
use unbound_widgets::breadcrumb::{
    BreadcrumbDesc, BreadcrumbTokens, Crumb, emit_crumb, emit_crumb_separator,
};
use unbound_widgets::button::{
    ButtonDesc, ButtonTokens, ButtonVariant as EngineButtonVariant, emit_button_with_tokens,
};
use unbound_widgets::checkbox::{CheckboxDesc, CheckboxTokens, emit_checkbox};
use unbound_widgets::menu::{
    MenuDesc, MenuItem, MenuItemRenderRow, MenuState, emit_menu_with_rows, menu_item_node,
};
use unbound_widgets::radio::{RadioDesc, RadioTokens, emit_radio};
use unbound_widgets::segmented::{
    SegmentedDesc, SegmentedTokens, emit_segmented_frame, emit_segmented_segment,
};
use unbound_widgets::select::{SelectDesc, SelectState, emit_select_with_glyphs};
use unbound_widgets::shell::{emit_brand_badge, emit_feature_card, emit_icon_button};
use unbound_widgets::slider::{SliderDesc, SliderTokens, emit_slider};
use unbound_widgets::switch::{SwitchDesc, SwitchTokens, emit_switch};
use unbound_widgets::{ControlState, WidgetCatalogId};

use crate::canvas::{AlignX, AlignY, Canvas, Visual, quads_bounds};
use crate::target::Target;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Subtle,
    Icon,
    OnHero,
    OnHeroSecondary,
}

pub fn button(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    label: &str,
    variant: ButtonVariant,
    enabled: bool,
) -> Visual {
    let start = canvas.span_start();
    let state = canvas.control_state(node, !enabled, false);
    let font_size = if variant == ButtonVariant::Icon {
        15.0
    } else {
        13.0
    };
    let (mut quads, _) = canvas.layout_text(label, rect, font_size, AlignX::Center, AlignY::Center);
    let mut desc = ButtonDesc::new(rect, label)
        .with_variant(carrier_variant(variant))
        .with_shadow(0.0)
        .with_centre_label(false)
        .with_focus_ring_gap(2.0);
    desc.font_size = font_size;
    let output = emit_button_with_tokens(node, &desc, state, button_tokens(variant), &mut quads);
    canvas.widget_output(WidgetCatalogId::Button, node, &output);
    if !enabled {
        canvas.control(
            node,
            rect,
            Role::Button,
            label,
            CursorKind::Pointer,
            true,
            false,
        );
    }
    canvas.record_span(node, start);
    visual_of(state)
}

fn carrier_variant(variant: ButtonVariant) -> EngineButtonVariant {
    match variant {
        ButtonVariant::Primary => EngineButtonVariant::Primary,
        ButtonVariant::Secondary | ButtonVariant::OnHeroSecondary => EngineButtonVariant::Secondary,
        ButtonVariant::Subtle => EngineButtonVariant::Subtle,
        ButtonVariant::Icon => EngineButtonVariant::Icon,
        ButtonVariant::OnHero => EngineButtonVariant::OnHero,
    }
}

fn button_tokens(variant: ButtonVariant) -> ButtonTokens {
    let focus_ring = Token::FOCUS_RING;
    match variant {
        ButtonVariant::Primary
        | ButtonVariant::Secondary
        | ButtonVariant::Subtle
        | ButtonVariant::Icon => carrier_variant(variant).tokens(),
        ButtonVariant::OnHero => ButtonTokens {
            fill: Token::ON_HERO,
            fill_hover: Token::ON_HERO,
            fill_pressed: Token::PRIMARY_SOFT,
            fill_disabled: Token::ON_HERO,
            border: Token::NONE,
            label: Token::PRIMARY,
            label_disabled: Token::PRIMARY,
            focus_ring,
        },
        ButtonVariant::OnHeroSecondary => ButtonTokens {
            fill: Token::HERO_SCRIM,
            fill_hover: Token::HERO_SCRIM,
            fill_pressed: Token::HERO_SCRIM,
            fill_disabled: Token::HERO_SCRIM,
            border: Token::ON_HERO,
            label: Token::ON_HERO,
            label_disabled: Token::ON_HERO,
            focus_ring,
        },
    }
}

pub fn toggle_switch(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    label: &str,
    on: bool,
    disabled: bool,
) -> Visual {
    let start = canvas.span_start();
    let state = canvas.control_state(node, disabled, on);
    let desc = SwitchDesc::new(rect, label).with_on(on);
    let (quads, _) = canvas.layout_text(
        label,
        Rect::new(
            rect.origin.x,
            rect.origin.y,
            (rect.size.x - 56.0).max(0.0),
            rect.size.y,
        ),
        13.0,
        AlignX::Start,
        AlignY::Center,
    );
    let output = emit_switch(node, &desc, state, &quads, SwitchTokens::standard());
    canvas.widget_output(WidgetCatalogId::ToggleSwitch, node, &output);
    canvas.record_span(node, start);
    visual_of(state)
}

fn visual_of(state: ControlState) -> Visual {
    if state.disabled {
        return Visual::Disabled;
    }
    match state.phase {
        unbound_widgets::PointerPhase::Idle => Visual::Idle,
        unbound_widgets::PointerPhase::Hovered => Visual::Hover,
        unbound_widgets::PointerPhase::Pressed => Visual::Pressed,
    }
}

pub fn checkbox(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    label: &str,
    checked: bool,
    disabled: bool,
) -> Visual {
    let start = canvas.span_start();
    let state = canvas.control_state(node, disabled, checked);
    let desc = CheckboxDesc::new(rect, label).with_checked(checked);
    let (mark, _) = canvas.layout_text("✓", desc.box_rect(), 12.0, AlignX::Center, AlignY::Center);
    let (quads, _) = canvas.layout_text(
        label,
        desc.label_rect(),
        13.0,
        AlignX::Start,
        AlignY::Center,
    );
    let output = emit_checkbox(
        node,
        &desc,
        state,
        &mark,
        &quads,
        CheckboxTokens::standard(),
    );
    canvas.widget_output(WidgetCatalogId::CheckBox, node, &output);
    canvas.record_span(node, start);
    visual_of(state)
}

pub fn radio(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    label: &str,
    selected: bool,
    disabled: bool,
) -> Visual {
    let start = canvas.span_start();
    let state = canvas.control_state(node, disabled, selected);
    let desc = RadioDesc::new(rect, label).with_selected(selected);
    let (quads, _) = canvas.layout_text(
        label,
        desc.label_rect(),
        13.0,
        AlignX::Start,
        AlignY::Center,
    );
    let output = emit_radio(node, &desc, state, &quads, RadioTokens::standard());
    canvas.widget_output(WidgetCatalogId::RadioButton, node, &output);
    canvas.record_span(node, start);
    visual_of(state)
}

pub fn slider(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    value: f32,
    min: f32,
    max: f32,
) -> Visual {
    let start = canvas.span_start();
    let state = canvas.control_state(node, false, false);
    let desc = SliderDesc::new(rect, "Slider", value, min, max);
    let output = emit_slider(node, &desc, state, &[], SliderTokens::standard());
    canvas.widget_output(WidgetCatalogId::Slider, node, &output);
    canvas.record_span(node, start);
    visual_of(state)
}

pub fn segmented(
    canvas: &mut Canvas<'_>,
    ids: &[u64],
    rect: Rect,
    labels: &[&str],
    selected: usize,
    disabled: bool,
    thumb: Option<f32>,
) {
    let mut desc = SegmentedDesc::new(rect, labels).with_selected(selected);
    if let Some(thumb) = thumb {
        desc = desc.with_thumb(thumb);
    }
    let tokens = SegmentedTokens::standard();
    let frame = emit_segmented_frame(&desc, tokens);
    canvas.widget_output(WidgetCatalogId::SelectorBar, 0, &frame);
    for index in 0..labels.len() {
        let seg_start = canvas.span_start();
        let slot_rect = desc.segment_rect(index);
        let state = canvas.control_state(ids[index], disabled, index == selected);
        let output = emit_segmented_segment(ids[index], &desc, index, state, &[], tokens);
        canvas.control_output(ids[index], &output);
        let label_color = if disabled {
            Token::TEXT_DISABLED.raw()
        } else if index == selected {
            tokens.label_selected.raw()
        } else {
            tokens.label.raw()
        };
        let text_rect = Rect::new(
            slot_rect.origin.x + 4.0,
            slot_rect.origin.y,
            (slot_rect.size.x - 8.0).max(1.0),
            slot_rect.size.y,
        );
        canvas.begin_clip(slot_rect);
        canvas.text_elided(
            labels[index],
            text_rect,
            12.0,
            label_color,
            AlignX::Center,
            AlignY::Center,
        );
        canvas.end_clip();
        canvas.record_span(ids[index], seg_start);
    }
}

pub struct SegmentedSlot<'a> {
    pub node: u64,
    pub label: &'a str,
    pub disabled: bool,
    pub a11y_label: Option<&'a str>,
    pub a11y_role: Option<Role>,
    pub font_size: Option<f32>,
    pub label_box: Option<(Rect, AlignX)>,
}

impl<'a> SegmentedSlot<'a> {
    #[must_use]
    pub const fn new(node: u64, label: &'a str) -> Self {
        Self {
            node,
            label,
            disabled: false,
            a11y_label: None,
            a11y_role: None,
            font_size: None,
            label_box: None,
        }
    }
}

pub fn segmented_slots(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    slots: &[SegmentedSlot<'_>],
    selected: usize,
    font_size: f32,
    item_widths: Option<Vec<f32>>,
) -> Vec<Rect> {
    let labels: Vec<&str> = slots.iter().map(|slot| slot.label).collect();
    let mut desc = SegmentedDesc::new(rect, &labels).with_selected(selected);
    if let Some(widths) = item_widths {
        desc = desc.with_item_widths(widths);
    }
    for (index, slot) in slots.iter().enumerate() {
        if slot.disabled {
            desc = desc.with_disabled(index, true);
        }
    }
    let tokens = SegmentedTokens::standard();
    let frame = emit_segmented_frame(&desc, tokens);
    canvas.widget_output(WidgetCatalogId::SelectorBar, 0, &frame);
    let mut segment_rects = Vec::with_capacity(slots.len());
    for (index, slot) in slots.iter().enumerate() {
        let seg_start = canvas.span_start();
        let seg_rect = desc.segment_rect(index);
        segment_rects.push(seg_rect);
        let state = canvas.control_state(slot.node, slot.disabled, index == selected);
        let (text_rect, align_x) = slot.label_box.unwrap_or((seg_rect, AlignX::Center));
        let (quads, _) = canvas.layout_text(
            slot.label,
            text_rect,
            slot.font_size.unwrap_or(font_size),
            align_x,
            AlignY::Center,
        );
        let mut output = emit_segmented_segment(slot.node, &desc, index, state, &quads, tokens);
        if slot.disabled && output.hit.is_none() {
            output.hit = Some(
                HitRegion::new(slot.node, HitLayer::Flow, u32::from(desc.z), seg_rect)
                    .with_cursor(CursorKind::Default),
            );
        }
        if let Some(a11y) = output.a11y.as_mut() {
            if let Some(custom_label) = slot.a11y_label {
                a11y.label = custom_label.to_owned();
            }
            if let Some(role) = slot.a11y_role {
                a11y.role = role;
            }
        }
        canvas.control_output(slot.node, &output);
        canvas.record_span(slot.node, seg_start);
    }
    segment_rects
}

pub fn select_trigger(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    display: &str,
    a11y_label: &str,
    open: bool,
) -> Visual {
    let start = canvas.span_start();
    let state = canvas.control_state(node, false, open);
    let mut desc = SelectDesc::new(rect, vec![display.to_string()]);
    desc.label = a11y_label.to_string();
    let mut select_state = SelectState::new();
    select_state.selected = Some(0);
    select_state.open = open;
    let text_rect = Rect::new(
        rect.origin.x + 10.0,
        rect.origin.y,
        (rect.size.x - 28.0).max(0.0),
        rect.size.y,
    );
    let (quads, _) = canvas.layout_text(display, text_rect, 12.0, AlignX::Start, AlignY::Center);
    let output = emit_select_with_glyphs(node, &desc, &select_state, state, &quads);
    canvas.widget_output(WidgetCatalogId::ComboBox, node, &output);
    canvas.record_span(node, start);
    visual_of(state)
}

pub const MENU_ROW_HEIGHT: f32 = 30.0;

const DROPDOWN_MENU_NODE: u64 = 97u64 << 56;

pub fn dropdown_menu(
    canvas: &mut Canvas<'_>,
    panel: Rect,
    options: &[(&str, Target)],
    selected: usize,
) {
    let items: Vec<MenuItem> = options
        .iter()
        .enumerate()
        .map(|(idx, &(label, _))| {
            let mut item = MenuItem::action(label);
            if idx == selected {
                item = item.selected(true);
            }
            item
        })
        .collect();
    let desc = MenuDesc::context_menu(panel, items).with_item_height(MENU_ROW_HEIGHT);

    let mut shaped_labels: Vec<Vec<unbound_text::GlyphQuad>> = Vec::with_capacity(options.len());
    let mut phases: Vec<unbound_widgets::PointerPhase> = Vec::with_capacity(options.len());
    for (idx, &(label, target)) in options.iter().enumerate() {
        let node = crate::target::id(target);
        let row = desc.item_rect(idx);
        let (quads, _) = canvas.layout_text(
            label,
            Rect::new(
                row.origin.x + 16.0,
                row.origin.y,
                (row.size.x - 24.0).max(0.0),
                row.size.y,
            ),
            12.0,
            AlignX::Start,
            AlignY::Center,
        );
        shaped_labels.push(quads);
        phases.push(canvas.control_state(node, false, idx == selected).phase);
    }

    let render_rows: Vec<MenuItemRenderRow<'_>> = shaped_labels
        .iter()
        .zip(phases.iter())
        .map(|(glyphs, &phase)| MenuItemRenderRow {
            label_glyphs: glyphs.as_slice(),
            shortcut_glyphs: &[],
            phase,
        })
        .collect();

    let (mut output, _) = emit_menu_with_rows(
        DROPDOWN_MENU_NODE,
        0,
        &desc,
        &MenuState::default(),
        ControlState::default(),
        &render_rows,
    );

    let mut key_map: rustc_hash::FxHashMap<u64, (u64, bool)> = rustc_hash::FxHashMap::default();
    for (idx, &(_, target)) in options.iter().enumerate() {
        key_map.insert(
            menu_item_node(DROPDOWN_MENU_NODE, idx),
            (crate::target::id(target), idx == selected),
        );
    }
    for hit in &mut output.sub_hits {
        if let Some(&(target_node, _)) = key_map.get(&hit.node) {
            hit.node = target_node;
            hit.layer = HitLayer::TransientPopup;
        }
    }
    for (sub_key, a11y) in &mut output.sub_a11y {
        if let Some(&(target_node, is_selected)) = key_map.get(sub_key) {
            *sub_key = target_node;
            a11y.selected = is_selected;
        }
    }
    for emit in &mut output.focus_emits {
        if let unbound_widgets::FocusEmit::Node(focus_node) = emit {
            if let Some(&(target_node, _)) = key_map.get(&focus_node.id.raw()) {
                focus_node.id = unbound_input::FocusId::new(target_node);
            }
        }
    }
    output.hit = None;
    output.a11y = None;
    canvas.with_z_floor(unbound_abi::LayerTier::TRANSIENT_POPUP_BASE, |c| {
        c.widget_output(WidgetCatalogId::MenuFlyout, 0, &output);
    });
}

pub fn breadcrumb(canvas: &mut Canvas<'_>, rect: Rect, labels: &[&str]) {
    if labels.is_empty() || rect.size.x <= 8.0 {
        return;
    }
    let crumbs: Vec<Crumb> = labels
        .iter()
        .enumerate()
        .map(|(idx, &label)| Crumb::new(idx as u64 + 1, label))
        .collect();
    let widths: Vec<f32> = labels
        .iter()
        .map(|label| canvas.labels.measure(label, 12.0).x)
        .collect();
    let desc = BreadcrumbDesc::new(rect, crumbs);
    let slots = desc.layout(&widths);
    let tokens = BreadcrumbTokens {
        text: Token::TEXT_SECONDARY,
        text_current: Token::TEXT_SECONDARY,
        separator: Token::TEXT_SECONDARY,
        ..BreadcrumbTokens::standard()
    };
    for slot in &slots {
        if let Some(index) = slot.crumb {
            let (quads, _) = canvas.layout_text(
                &desc.crumbs[index].label,
                slot.rect,
                12.0,
                AlignX::Start,
                AlignY::Center,
            );
            let mut out = emit_crumb(&desc, slot, ControlState::default(), &quads, tokens);
            out.hit = None;
            out.a11y = None;
            out.focusable = false;
            canvas.widget_output(WidgetCatalogId::BreadcrumbBar, 0, &out);
        }
        if slot.separator {
            let sep = emit_crumb_separator(&desc, slot, tokens);
            canvas.control_output(0, &sep);
        }
    }
}

pub fn nav_row(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    label: &str,
    selected: bool,
    indent: f32,
) {
    let start = canvas.span_start();
    let palette = *canvas.palette;
    let visual = canvas.visual(node, false);
    let background = if selected {
        palette.nav_selected
    } else if visual.is_hovered() {
        palette.nav_hover
    } else {
        palette.nav_bg
    };
    canvas.rect(rect, 4.0, background, 0, 0.0, 0.0);
    canvas.rect_faded(
        Rect::new(
            rect.origin.x - 10.0,
            rect.origin.y + 8.0,
            3.0,
            rect.size.y - 16.0,
        ),
        2.0,
        palette.primary,
        if selected { 1.0 } else { 0.0 },
    );
    canvas.text(
        label,
        Rect::new(
            rect.origin.x + indent,
            rect.origin.y,
            rect.size.x - indent,
            rect.size.y,
        ),
        13.0,
        if selected {
            palette.nav_text
        } else {
            palette.nav_text_muted
        },
        AlignX::Start,
        AlignY::Center,
    );
    canvas.control(
        node,
        rect,
        Role::Link,
        label,
        CursorKind::Pointer,
        false,
        selected,
    );
    canvas.record_span(node, start);
}

#[must_use]
pub fn measure_status_dot_label(canvas: &mut Canvas<'_>, label: &str, size: f32) -> f32 {
    let font_size = size.max(12.0);
    let measured = canvas.labels.measure(label, font_size);
    6.0 + 6.0 + measured.x
}

pub fn status_dot_label(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    label: &str,
    dot_color: u16,
    text_color: u16,
    size: f32,
) -> Rect {
    let font_size = size.max(12.0);
    let dot_size = 6.0;
    let gap = 6.0;
    let width = measure_status_dot_label(canvas, label, font_size);
    let actual_rect = Rect::new(rect.origin.x, rect.origin.y, width, rect.size.y);
    let dot_y = rect.origin.y + (rect.size.y - dot_size) * 0.5;
    canvas.rect(
        Rect::new(rect.origin.x, dot_y, dot_size, dot_size),
        3.0,
        dot_color,
        0,
        0.0,
        0.0,
    );
    let text_rect = Rect::new(
        rect.origin.x + dot_size + gap,
        rect.origin.y,
        (width - dot_size - gap).max(1.0),
        rect.size.y,
    );
    canvas.text(
        label,
        text_rect,
        font_size,
        text_color,
        AlignX::Start,
        AlignY::Center,
    );
    actual_rect
}

pub use unbound_icons::FluentIcon as Icon;
pub use unbound_widgets::shell::{
    AppBrandBadgeDesc, FeatureCardDesc, HeroBackdropDesc, IconButtonDesc,
};

pub fn icon(canvas: &mut Canvas<'_>, kind: Icon, rect: Rect, color: u16, _background: u16) {
    let optical_size = rect.width().min(rect.height()).max(1.0);
    let options = unbound_icons::IconRenderOptions::new(Token::new(color)).with_z(canvas.z());
    canvas.control_output(
        0,
        &unbound_widgets::WidgetOutput {
            icons: vec![unbound_widgets::IconDrawCommand::centered(
                unbound_icons::IconSource::fluent(kind),
                rect,
                optical_size,
                options,
            )],
            ..Default::default()
        },
    );
}

pub fn brand_badge(canvas: &mut Canvas<'_>, rect: Rect, letter: &str) {
    let mut desc = AppBrandBadgeDesc::new(letter).size(rect.size.x).radius(8.0);
    desc.rect = rect;
    let (quads, _) = canvas.layout_text(&desc.symbol, rect, 15.0, AlignX::Center, AlignY::Center);
    let output = emit_brand_badge(&desc, &quads);
    canvas.control_output(0, &output);
}

#[allow(clippy::too_many_arguments)]
pub fn feature_card(
    canvas: &mut Canvas<'_>,
    node: u64,
    cell: Rect,
    kind: Icon,
    title: &str,
    subtitle: &str,
    a11y_label: &str,
) {
    let start = canvas.span_start();
    let desc = FeatureCardDesc::new(title, subtitle, kind)
        .with_rect(cell)
        .radius(8.0);
    let state = canvas.control_state(node, false, false);
    let (title_quads, _) = canvas.layout_text(
        &desc.title,
        desc.title_rect(),
        14.0,
        AlignX::Start,
        AlignY::Top,
    );
    let sub_rect = desc.subtitle_rect();
    let sub_x = canvas.snap_value(sub_rect.origin.x);
    let sub_y = canvas.snap_value(sub_rect.origin.y);
    let subtitle_quads = canvas.labels.layout_wrapped(
        &desc.subtitle,
        unbound_math::Vec2::new(sub_x, sub_y),
        12.0,
        sub_rect.size.x.max(1.0),
    );
    let mut output = emit_feature_card(node, &desc, state, &title_quads, &subtitle_quads);
    if !a11y_label.is_empty() {
        if let Some(a11y) = output.a11y.as_mut() {
            a11y.label = a11y_label.to_owned();
        }
    }
    canvas.control_output(node, &output);
    canvas.record_span(node, start);
}

pub fn icon_button(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    kind: Icon,
    label: &str,
    selected: bool,
) {
    let start = canvas.span_start();
    let state = canvas.control_state(node, false, selected);
    let desc = IconButtonDesc::new(kind, label)
        .with_rect(rect)
        .selected(selected)
        .radius(4.0);
    let output = emit_icon_button(node, &desc, state);
    canvas.widget_output(WidgetCatalogId::Button, node, &output);
    canvas.record_span(node, start);
}

#[must_use]
pub fn glyph_count(quads: &[unbound_text::GlyphQuad]) -> usize {
    quads_bounds(quads).map_or(0, |_| quads.len())
}

#[must_use]
pub fn demo_id(page: u8, card: u8, part: u16) -> u64 {
    crate::target::id(Target::Demo(page, card, part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_button_tokens_delegate_to_engine_variant() {
        for (showcase_var, engine_var) in [
            (ButtonVariant::Primary, EngineButtonVariant::Primary),
            (ButtonVariant::Secondary, EngineButtonVariant::Secondary),
            (ButtonVariant::Subtle, EngineButtonVariant::Subtle),
            (ButtonVariant::Icon, EngineButtonVariant::Icon),
        ] {
            assert_eq!(button_tokens(showcase_var), engine_var.tokens());
        }
    }
}
