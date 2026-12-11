//! 小型、可复用的展厅控件。
//!
//! 它们并非第二套控件框架：每个函数都是基于 [`Canvas`] 的纯渲染器。
//! 标识、悬停、按压与焦点均由调用方传入，与最初按钮确立的契约完全一致。
//!

use accesskit::Role;
use unbound_input::CursorKind;
use unbound_input::HitRegion;
use unbound_math::Rect;
use unbound_theme::Token;
use unbound_widgets::badge::{BadgeDesc, BadgeVariant, emit_badge};
use unbound_widgets::breadcrumb::{
    BreadcrumbDesc, BreadcrumbTokens, Crumb, emit_crumb, emit_crumb_separator,
};
use unbound_widgets::button::{
    ButtonDesc, ButtonTokens, ButtonVariant as EngineButtonVariant, emit_button_with_tokens,
};
use unbound_widgets::checkbox::{CheckboxDesc, CheckboxTokens, emit_checkbox};
use unbound_widgets::menu::{
    MENU_LAYER, MenuDesc, MenuItem, MenuItemRenderRow, MenuState, emit_menu_with_rows,
    menu_item_node,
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

/// 按钮的视觉权重。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Subtle,
    Icon,
    /// 高饱和度首屏表面上的主行动号召按钮。
    ///
    /// 蓝色渐变背景上的实心蓝色按钮几乎没有对比度，因此主操作采用带品牌色标签的
    /// 纯白胶囊，次操作采用带细边框的深色半透明胶囊。
    ///
    ///
    OnHero,
    /// 首屏表面上的次要行动号召按钮。
    OnHeroSecondary,
}

/// 展厅按钮。返回其实际绘制的视觉状态。
///
/// 控件本身位于引擎层：外壳仅提供几何信息、塑形后的标签以及各变体的颜色槽位，
/// 从而使五种状态和焦点环均来自 [`emit_button_with_tokens`]，而非第二套手绘实现。
///
///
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
        // 引擎会丢弃禁用按钮的命中区域；展厅则像手绘版本那样，
        // 让禁用按钮继续吸收点击。
        //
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

/// 用作载体的引擎变体。
///
/// 颜色槽位是显式传入的，因此载体从不决定调色板；它仅用于保持描述符可读。
///
fn carrier_variant(variant: ButtonVariant) -> EngineButtonVariant {
    match variant {
        ButtonVariant::Primary => EngineButtonVariant::Primary,
        ButtonVariant::Secondary | ButtonVariant::OnHeroSecondary => EngineButtonVariant::Secondary,
        ButtonVariant::Subtle => EngineButtonVariant::Subtle,
        ButtonVariant::Icon => EngineButtonVariant::Icon,
        ButtonVariant::OnHero => EngineButtonVariant::OnHero,
    }
}

/// 各展厅变体绘制时使用的颜色槽位。
///
/// 这些槽位与手绘按钮完全一致，从而保证迁移后的页面像素级一致：
/// 引擎自身的默认值在三处有所不同（Primary 的边框、所有的 `label_disabled`、
/// 以及 Secondary 的禁用填充），此处予以覆盖。
///
fn button_tokens(variant: ButtonVariant) -> ButtonTokens {
    let focus_ring = Token::FOCUS_RING;
    match variant {
        ButtonVariant::Primary => ButtonTokens {
            fill: Token::PRIMARY,
            fill_hover: Token::PRIMARY_HOVER,
            fill_pressed: Token::PRIMARY_PRESSED,
            fill_disabled: Token::DISABLED,
            border: Token::NONE,
            label: Token::ON_PRIMARY,
            label_disabled: Token::TEXT_SECONDARY,
            focus_ring,
        },
        ButtonVariant::Secondary => ButtonTokens {
            fill: Token::CARD_BG,
            fill_hover: Token::CONTROL_HOVER,
            fill_pressed: Token::CONTROL_HOVER,
            fill_disabled: Token::CARD_BG,
            border: Token::CARD_BORDER,
            label: Token::TEXT_PRIMARY,
            label_disabled: Token::TEXT_SECONDARY,
            focus_ring,
        },
        ButtonVariant::Subtle | ButtonVariant::Icon => ButtonTokens {
            fill: Token::NONE,
            fill_hover: Token::CONTROL_HOVER,
            fill_pressed: Token::NAV_SELECTED,
            fill_disabled: Token::NONE,
            border: Token::NONE,
            label: Token::PRIMARY,
            label_disabled: Token::TEXT_SECONDARY,
            focus_ring,
        },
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

/// 带标签和开关的行。
///
/// 控件本身位于引擎层（[`unbound_widgets::switch`]）：
/// 外壳仅提供行几何信息与塑形后的标签。
///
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

/// 将控件状态转换为外壳自身的视觉词汇。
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

/// 复选框行。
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

/// 单选按钮行。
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

/// 水平滑块。`value` 位于 `[min, max]` 区间内。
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

/// 分段胶囊控件。
///
/// 各槽位构成均匀网格，高亮区域四边各内缩两像素，使标签绝不触碰边框：
/// 43 px 的槽位可容纳 `"100%"`，并在两侧保留七像素的呼吸空间。
///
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
        // 窄槽内强制按槽宽尾省略并施加单槽裁剪，防止相邻槽位文字溢出重叠。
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

/// 单个分段槽位的扩展配置（支持逐槽禁用、自定义字号与无障碍覆盖）。
pub struct SegmentedSlot<'a> {
    /// 槽位节点键。
    pub node: u64,
    /// 槽位显示标签。
    pub label: &'a str,
    /// 该槽位是否禁用交互。
    pub disabled: bool,
    /// 可选自定义无障碍标签（`None` 时沿用 `label`）。
    pub a11y_label: Option<&'a str>,
    /// 可选自定义无障碍角色（`None` 时沿用分段控件默认 `Role::Tab`）。
    pub a11y_role: Option<Role>,
    /// 可选单槽字号覆盖（`None` 时沿用整组默认字号）。
    pub font_size: Option<f32>,
    /// 可选标签排布矩形与水平对齐方式（`None` 时居中排布于整个槽位）。
    pub label_box: Option<(Rect, AlignX)>,
}

impl<'a> SegmentedSlot<'a> {
    /// 构造标准启用态分段槽位。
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

/// 渲染支持逐槽禁用、自定义宽列与无障碍覆盖的 `unbound-widgets` 分段控件。
///
/// 统一经 [`emit_segmented_frame`] 与 [`emit_segmented_segment`] 消费
/// [`SegmentedTokens::standard`]（选中背景 `Token::PRIMARY`、选中文字 `Token::ON_PRIMARY`），
/// 并返回每个槽位实际布局矩形供调用方叠加附加徽标或说明文本。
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
            // 为禁用槽位保留被动命中包围盒（指针不呈手型且语义标记 disabled），
            // 便于无头回归测试定位并验证点击禁用项不产生状态变化。
            output.hit = Some(
                HitRegion::new(slot.node, 1, u32::from(desc.z), seg_rect)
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

/// 紧凑型下拉选择触发器（用于标题栏语言选择与窗口缩放大小下拉框）。
///
/// 复用引擎层的 [`emit_select_with_glyphs`]，在所有指针状态下发射恒定数量的图元
/// （背景表面 + 边框 + 两条箭头曲线段 + 字形 + 焦点环），保证悬停仅产生局部切片修补。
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
    let (quads, _) = canvas.layout_text(display, text_rect, 11.5, AlignX::Start, AlignY::Center);
    let output = emit_select_with_glyphs(node, &desc, &select_state, state, &quads);
    canvas.widget_output(WidgetCatalogId::ComboBox, node, &output);
    canvas.record_span(node, start);
    visual_of(state)
}

/// 标题栏下拉菜单的行高（绘制与无障碍语义节点共用，避免两处魔数漂移）。
pub const MENU_ROW_HEIGHT: f32 = 30.0;

/// 下拉菜单容器的内部临时节点标识（高位标签避开 `target.rs` 的 1..=26，子热区会重映射回真实 `Target`）。
const DROPDOWN_MENU_NODE: u64 = 97u64 << 56;

/// 标题栏锚定下拉菜单浮层（基于 [`MenuDesc`] 与 [`emit_menu_with_rows`]，绘制在 Portal 层级 2）。
///
/// `panel` 由调用方经 `shell::dropdown_panel_rect` 统一求解，使绘制几何与无障碍语义节点
/// 共用同一份面板矩形，避免两处重复推导而产生漂移。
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
            11.5,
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

    // 将菜单项子热区、无障碍节点与焦点序重映射回展厅自身的稳定 `Target` 标识。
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
            hit.layer = MENU_LAYER;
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
    // 外壳自身管理面板外点击关闭逻辑，避免菜单底板容器热区干扰 `target::decode`。
    output.hit = None;
    output.a11y = None;
    canvas.widget_output(WidgetCatalogId::MenuFlyout, 0, &output);
}

/// 顶栏面包屑路径条（基于 [`BreadcrumbDesc`]、[`emit_crumb`] 与 [`emit_crumb_separator`]）。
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
        .map(|label| canvas.labels.measure(label, 10.5).x)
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
                10.5,
                AlignX::Start,
                AlignY::Center,
            );
            let mut out = emit_crumb(&desc, slot, ControlState::default(), &quads, tokens);
            // 顶栏面包屑当前为只读路径提示，不注册额外交互热区或覆盖根节点语义。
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

/// 导航行：选中胶囊、标签以及可选的尾部提示。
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
    // 无论处于何种状态，该行始终绘制两个图元——背景与强调条。
    // 空闲时背景槽位采用导航窗格自身的颜色，强调条淡出，
    // 因此两种状态都不会改变该行所拥有的图元数量。
    //
    let background = if selected {
        palette.nav_selected
    } else if visual.is_hovered() {
        palette.nav_hover
    } else {
        palette.nav_bg
    };
    canvas.rect(rect, 8.0, background, 0, 0.0, 0.0);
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

/// 小号胶囊徽章。
pub fn badge(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    label: &str,
    foreground: u16,
    background: u16,
) -> Rect {
    badge_sized(canvas, rect, label, foreground, background, 11.0)
}

/// 将展厅调色板前/背景槽位映射为 [`BadgeVariant`]。
fn badge_variant_for(foreground: u16, background: u16) -> BadgeVariant {
    if foreground == Token::SUCCESS.raw() || background == Token::SUCCESS_SOFT.raw() {
        BadgeVariant::Success
    } else if foreground == Token::WARNING.raw() || background == Token::WARNING_SOFT.raw() {
        BadgeVariant::Warning
    } else if foreground == Token::ERROR.raw() || background == Token::ERROR_SOFT.raw() {
        BadgeVariant::Error
    } else if foreground == Token::PRIMARY.raw()
        || foreground == Token::ON_PRIMARY.raw()
        || background == Token::PRIMARY.raw()
        || background == Token::PRIMARY_SOFT.raw()
    {
        BadgeVariant::Primary
    } else {
        BadgeVariant::Neutral
    }
}

/// 测量胶囊徽章在指定字号下的渲染宽度（全站徽章测宽单一事实源）。
#[must_use]
pub fn measure_badge(canvas: &mut Canvas<'_>, label: &str, size: f32) -> f32 {
    let measured = canvas.labels.measure(label, size);
    (measured.x + 16.0).max(28.0)
}

/// 指定字号的胶囊徽章（基于 [`BadgeDesc`] 与 [`emit_badge`]）。
///
/// 宽度始终由 [`measure_badge`] 依据同一字号计算，
/// 以便调用方按返回的矩形推进游标，避免胶囊之间发生重叠。
///
pub fn badge_sized(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    label: &str,
    foreground: u16,
    background: u16,
    size: f32,
) -> Rect {
    let width = measure_badge(canvas, label, size);
    let rect = Rect::new(rect.origin.x, rect.origin.y, width, rect.size.y);
    let desc = BadgeDesc::new(rect, label).variant(badge_variant_for(foreground, background));
    let (quads, _) = canvas.layout_text(label, rect, size, AlignX::Center, AlignY::Center);
    let mut output = emit_badge(&desc, &quads);
    // 装饰性徽章使用 `node = 0`，避免在语义树中覆写节点 0。
    output.a11y = None;
    canvas.widget_output(WidgetCatalogId::InfoBadge, 0, &output);
    rect
}

/// 以右边缘 `right_x` 为锚点绘制右对齐胶囊徽章，返回实际渲染矩形。
#[allow(clippy::too_many_arguments)]
pub fn badge_right_aligned(
    canvas: &mut Canvas<'_>,
    right_x: f32,
    y: f32,
    h: f32,
    label: &str,
    fg: u16,
    bg: u16,
    size: f32,
) -> Rect {
    let width = measure_badge(canvas, label, size);
    let rect = Rect::new(right_x - width, y, width, h);
    badge_sized(canvas, rect, label, fg, bg, size)
}

pub use unbound_icons::FluentIcon as Icon;
pub use unbound_widgets::shell::{
    AppBrandBadgeDesc, FeatureCardDesc, HeroBackdropDesc, IconButtonDesc,
};

/// 将图标居中绘制在 `rect` 中。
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

/// 应用品牌徽标（基于 [`AppBrandBadgeDesc`] 与 [`emit_brand_badge`]）。
pub fn brand_badge(canvas: &mut Canvas<'_>, rect: Rect, letter: &str) {
    let mut desc = AppBrandBadgeDesc::new(letter).size(rect.size.x).radius(8.0);
    desc.rect = rect;
    let (quads, _) = canvas.layout_text(&desc.symbol, rect, 15.0, AlignX::Center, AlignY::Center);
    let output = emit_brand_badge(&desc, &quads);
    canvas.control_output(0, &output);
}

/// 展厅特性入口卡片（基于 [`FeatureCardDesc`] 与 [`emit_feature_card`]）。
#[allow(clippy::too_many_arguments)]
pub fn feature_card(
    canvas: &mut Canvas<'_>,
    node: u64,
    cell: Rect,
    kind: Icon,
    title: &str,
    subtitle: &str,
    a11y_label: &str,
    accent_index: usize,
) {
    let start = canvas.span_start();
    let (accent_fg, accent_bg) = match accent_index {
        0 => (Token::PRIMARY, Token::PRIMARY_SOFT),
        1 => (Token::SUCCESS, Token::SUCCESS_SOFT),
        2 => (Token::WARNING, Token::WARNING_SOFT),
        _ => (Token::SECONDARY, Token::SECONDARY_SOFT),
    };
    let desc = FeatureCardDesc::new(title, subtitle, kind)
        .with_rect(cell)
        .accent(accent_fg, accent_bg);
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
        11.5,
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

/// 可点击的图标按钮（基于 [`IconButtonDesc`] 与 [`emit_icon_button`]）。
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
        .radius(8.0);
    let output = emit_icon_button(node, &desc, state);
    canvas.widget_output(WidgetCatalogId::Button, node, &output);
    canvas.record_span(node, start);
}

/// 字形序列的图元计数，供遥测页面使用。
#[must_use]
pub fn glyph_count(quads: &[unbound_text::GlyphQuad]) -> usize {
    quads_bounds(quads).map_or(0, |_| quads.len())
}

/// 演示部件标识辅助函数。
#[must_use]
pub fn demo_id(page: u8, card: u8, part: u16) -> u64 {
    crate::target::id(Target::Demo(page, card, part))
}
