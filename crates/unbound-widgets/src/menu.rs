
use accesskit::{Role, Toggled};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_icons::{AnimatedIconPreset, FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CommandId, CommandRegistry, CursorKind, HitRegion, KeyDisplayDialect, KeymapOverrides,
    HitLayer, ShortcutDisplaySpec, parse_shortcut_str,
};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_text::pinyin::{PinyinConfig, PinyinMatcher, global_pinyin_config};
use unbound_theme::{SurfaceOverride, SurfaceStyle, Token, concentric_inner_radii};

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::icon_renderer::IconDrawCommand;
use crate::kbd::{KbdSize, KbdVariant};
use crate::overlay::{NestedHoverPopoverState, OverlayEntry, OverlayMotionKind};
use crate::primitive::{glyphs, instance, outlined, surface, surface_radii};
use crate::scroll::{
    ScrollBarDesc, ScrollPointerEvent, ScrollState, ScrollViewDesc, emit_scrollbar,
};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::shell::{
    WidgetIcon, icon_motion_active_loop, icon_motion_m1_dense, push_widget_icon_command,
    push_widget_icon_command_with_motion,
};
use crate::shortcut_hint::{OverflowPolicy, ShortcutHintDesc, emit_shortcut_hint};
use crate::shortcut_hint_popover::emit_shortcut_hint_popover_into_output_with_text_ctx;
use crate::style_patch::{StylePatch, WidgetStyleDefaults};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::{ControlState, PointerPhase, WidgetDesc, WidgetOutput};

pub const MENU_ITEM_HEIGHT: f32 = 37.0;
pub const CONTEXT_MENU_ITEM_HEIGHT: f32 = 36.0;
pub const MENU_PANEL_PADDING: f32 = 4.0;
pub const MENU_ITEM_RADIUS: f32 = 4.0;
pub const MENU_ICON_SIZE: f32 = 16.0;
pub const MENU_ICON_GAP: f32 = 12.0;
pub const MENU_INDICATOR_SLOT_WIDTH: f32 = 12.0;
pub const MENU_INDICATOR_GAP: f32 = 6.0;
pub const MENU_INDICATOR_ADVANCE: f32 = MENU_INDICATOR_SLOT_WIDTH + MENU_INDICATOR_GAP;
pub const MENU_SWITCH_PILL_WIDTH: f32 = 28.0;
pub const MENU_SWITCH_PILL_HEIGHT: f32 = 16.0;
pub const MENU_SWITCH_KNOB_SIZE: f32 = 10.0;
pub const MENU_SWITCH_PILL_GAP: f32 = 12.0;
pub const MENU_RADIO_DOT_SIZE: f32 = 5.0;
pub const MENU_CHECK_ICON_SIZE: f32 = 12.0;
pub const MENU_SEPARATOR_HEIGHT: f32 = 9.0;
pub const MENU_SHADOW: f32 = OverlayElevationTier::Menu.shadow_radius();
pub const MENU_RADIUS: f32 = 8.0;
pub const MENU_BORDER_WIDTH: f32 = 1.0;
pub const MENU_BACKDROP_BLUR: f32 = crate::overlay::AcrylicPreset::Transient.default_blur();
pub const MENU_ACRYLIC_SURFACE_OPACITY: f32 = crate::overlay::ACRYLIC_SURFACE_GLAZE_OPACITY;
const MENU_SUBMENU_ARROW_SIZE: f32 = 12.0;
pub const MENU_MIN_LABEL_WIDTH: f32 = 56.0;
pub const MENU_LABEL_SHORTCUT_GAP: f32 = 12.0;
pub const MENU_QUICK_BAR_HEIGHT: f32 = 56.0;
pub const MENU_QUICK_ACTION_ICON_SIZE: f32 = 18.0;
pub const MENU_QUICK_ACTION_LABEL_SIZE: f32 = 12.0;
pub const MENU_QUICK_ACTION_MIN_WIDTH: f32 = 60.0;
pub type MenuFooter = crate::input_dropdown::InputDropdownFooter;
pub const MENU_FOOTER_HEIGHT: f32 = crate::input_dropdown::INPUT_DROPDOWN_FOOTER_HEIGHT;
pub const MENU_FOOTER_DIVIDER_HEIGHT: f32 =
    crate::input_dropdown::INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT;
pub const MENU_FOOTER_KEYBOARD_BUTTON_SIZE: f32 =
    crate::input_dropdown::INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE;
pub const MENU_FOOTER_CAPTION_FONT_SIZE: f32 =
    crate::input_dropdown::INPUT_DROPDOWN_CAPTION_FONT_SIZE;
pub const MENU_SLIDER_ITEM_HEIGHT: f32 = 52.0;
pub const MENU_SLIDER_HEADER_HEIGHT: f32 = 24.0;
pub const MENU_SLIDER_TRACK_HEIGHT: f32 = crate::slider::SLIDER_TRACK;
pub const MENU_SLIDER_THUMB_SIZE: f32 = 16.0;
pub const MENU_SLIDER_THUMB_DOT: f32 = 8.0;
pub const MENU_SLIDER_MIN_WIDTH: f32 = 220.0;

#[derive(Clone, Debug, PartialEq)]
pub struct RowShortcutArbitration {
    pub label_max_width: f32,
    pub shortcut_hint: Option<ShortcutHintDesc>,
}

#[must_use]
pub fn measure_shortcut_column_width<I, S>(
    specs: I,
    dialect: KeyDisplayDialect,
    size: KbdSize,
    variant: KbdVariant,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> f32
where
    I: IntoIterator<Item = S>,
    S: std::borrow::Borrow<ShortcutDisplaySpec>,
{
    let mut max_w = 0.0_f32;
    for spec in specs {
        let spec = spec.borrow();
        if spec.is_empty() {
            continue;
        }
        let layout = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(dialect)
            .with_size(size)
            .with_variant(variant)
            .compute_layout(text_ctx.as_deref_mut());
        max_w = max_w.max(layout.bounds.width());
    }
    max_w
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn arbitrate_row_shortcut(
    content_left: f32,
    content_right: f32,
    row_y: f32,
    row_height: f32,
    full_label_width: f32,
    spec: Option<&ShortcutDisplaySpec>,
    dialect: KeyDisplayDialect,
    size: KbdSize,
    variant: KbdVariant,
    z: u16,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> RowShortcutArbitration {
    arbitrate_row_shortcut_aligned(
        content_left,
        content_right,
        row_y,
        row_height,
        full_label_width,
        spec,
        dialect,
        size,
        variant,
        z,
        None,
        text_ctx,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn arbitrate_row_shortcut_aligned(
    content_left: f32,
    content_right: f32,
    row_y: f32,
    row_height: f32,
    full_label_width: f32,
    spec: Option<&ShortcutDisplaySpec>,
    dialect: KeyDisplayDialect,
    size: KbdSize,
    variant: KbdVariant,
    z: u16,
    aligned_column_width: Option<f32>,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> RowShortcutArbitration {
    let total_span = (content_right - content_left).max(0.0);
    let Some(spec) = spec.filter(|s| !s.is_empty()) else {
        return RowShortcutArbitration {
            label_max_width: total_span,
            shortcut_hint: None,
        };
    };

    let (shortcut_avail, aligned_col_w) =
        match aligned_column_width.filter(|w| w.is_finite() && *w > 0.0) {
            Some(raw_col_w) => {
                let min_label_floor = MENU_MIN_LABEL_WIDTH.min(total_span);
                let max_slot_w = (total_span - min_label_floor - MENU_LABEL_SHORTCUT_GAP).max(0.0);
                let col_w = raw_col_w.min(max_slot_w);
                (col_w, Some(col_w))
            }
            None => {
                let min_label = MENU_MIN_LABEL_WIDTH
                    .min(full_label_width.max(0.0))
                    .min(total_span);
                let avail = (total_span - min_label - MENU_LABEL_SHORTCUT_GAP).max(0.0);
                (avail, None)
            }
        };

    let probe = ShortcutHintDesc::from_spec(
        Rect::new(0.0, row_y, shortcut_avail, size.height()),
        spec.clone(),
    )
    .with_dialect(dialect)
    .with_size(size)
    .with_variant(variant)
    .with_overflow_policy(OverflowPolicy::Hide)
    .with_available_width(Some(shortcut_avail))
    .with_z(z);

    let layout = probe.compute_layout(text_ctx);
    if layout.is_hidden() {
        return RowShortcutArbitration {
            label_max_width: total_span,
            shortcut_hint: None,
        };
    }

    let hint_w = layout.bounds.width();
    let hint_h = size.height();
    let hint_x = if let Some(col_w) = aligned_col_w {
        (content_right - col_w).max(content_left)
    } else {
        let min_label = MENU_MIN_LABEL_WIDTH
            .min(full_label_width.max(0.0))
            .min(total_span);
        (content_right - hint_w).max(content_left + min_label + MENU_LABEL_SHORTCUT_GAP)
    };
    let hint_y = row_y + (row_height - hint_h).max(0.0) * 0.5;
    let mut hint = probe;
    hint.rect = Rect::new(hint_x, hint_y, hint_w, hint_h);
    let label_max_width = (hint_x - MENU_LABEL_SHORTCUT_GAP - content_left).max(0.0);

    RowShortcutArbitration {
        label_max_width,
        shortcut_hint: Some(hint),
    }
}

pub(crate) struct TrailingShortcutSlot {
    pub(crate) hint_desc: ShortcutHintDesc,
    pub(crate) slot_width: f32,
    pub(crate) hint_width: f32,
    pub(crate) dialect: KeyDisplayDialect,
}

#[must_use]
pub(crate) fn resolve_trailing_shortcut_slot(
    spec: &ShortcutDisplaySpec,
    dialect: KeyDisplayDialect,
    size: KbdSize,
    avail_w: f32,
    aligned_column_width: Option<f32>,
    z: u16,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> Option<TrailingShortcutSlot> {
    let aligned_col_w = aligned_column_width
        .filter(|w| w.is_finite() && *w > 0.0)
        .map(|w| w.min(avail_w));
    let effective_avail_w = aligned_col_w.unwrap_or(avail_w);
    let hint_desc = ShortcutHintDesc::from_spec(
        Rect::new(0.0, 0.0, effective_avail_w, size.height()),
        spec.clone(),
    )
    .with_variant(KbdVariant::Plain)
    .with_size(size)
    .with_overflow_policy(OverflowPolicy::Hide)
    .with_dialect(dialect)
    .with_available_width(Some(effective_avail_w))
    .with_z(z);
    let layout = hint_desc.compute_layout(text_ctx);
    if layout.is_hidden() {
        return None;
    }
    let hint_width = layout.bounds.width();
    let slot_width = aligned_col_w.unwrap_or(hint_width);
    Some(TrailingShortcutSlot {
        hint_desc,
        slot_width,
        hint_width,
        dialect: layout.dialect,
    })
}

#[must_use]
pub const fn menu_item_node(menu_key: u64, index: usize) -> u64 {
    menu_key ^ 0x4D45_4E55_0000_0000u64 ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 3
}

#[must_use]
pub const fn menu_quick_action_node(menu_key: u64, index: usize) -> u64 {
    menu_key ^ 0x5155_4943_4B00_0000u64 ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 7
}

#[must_use]
pub const fn menu_footer_keyboard_node(menu_key: u64) -> u64 {
    menu_key ^ 0x4D46_4F4F_5445_5201u64
}

#[must_use]
pub const fn menu_footer_shortcut_popover_key(menu_key: u64) -> u64 {
    menu_key ^ 0x4D46_4F4F_5445_5202u64
}

#[must_use]
pub fn submenu_panel_node(menu_key: u64, path: &[usize]) -> u64 {
    if path.is_empty() {
        return menu_key;
    }
    let mut key = menu_key ^ 0x5355_424D_454E_5500u64;
    for (depth, &index) in path.iter().enumerate() {
        let mix = ((depth as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15u64))
            ^ ((index as u64 + 1).wrapping_mul(0xBF58_476D_1CE4_E5B9u64));
        key = key.rotate_left(13) ^ mix;
    }
    key
}

#[must_use]
pub fn place_submenu_rect(
    parent_item_rect: Rect,
    submenu_size: unbound_math::Vec2,
    viewport: Rect,
) -> Rect {
    let vw = viewport.width().max(1.0);
    let vh = viewport.height().max(1.0);
    let w = submenu_size.x.max(1.0).min(vw);
    let h = submenu_size.y.max(1.0).min(vh);
    let max_x = (viewport.max().x - w).max(viewport.origin.x);
    let max_y = (viewport.max().y - h).max(viewport.origin.y);

    let right_x = parent_item_rect.max().x;
    let x = if right_x + w <= viewport.max().x {
        right_x
    } else {
        parent_item_rect.origin.x - w
    }
    .clamp(viewport.origin.x, max_x);

    let preferred_y = parent_item_rect.origin.y - MENU_PANEL_PADDING;
    let y = preferred_y.clamp(viewport.origin.y, max_y);
    Rect::new(x, y, w, h)
}

#[must_use]
fn items_have_indicator_column(items: &[MenuItem]) -> bool {
    items.iter().any(|it| {
        !it.separator && !it.is_switch && (it.radio == Some(true) || it.checked == Some(true))
    })
}

#[must_use]
fn row_content_right(pill_right: f32, label_left: f32, item: &MenuItem) -> f32 {
    if item.is_switch {
        (pill_right - 10.0 - MENU_SWITCH_PILL_WIDTH - MENU_SWITCH_PILL_GAP).max(label_left)
    } else if item.has_submenu() {
        (pill_right - 30.0).max(label_left)
    } else {
        (pill_right - 10.0).max(label_left)
    }
}

#[must_use]
fn switch_track_rect(pill: Rect, row: Rect) -> Rect {
    Rect::new(
        pill.max().x - 10.0 - MENU_SWITCH_PILL_WIDTH,
        row.origin.y + (row.size.y - MENU_SWITCH_PILL_HEIGHT) * 0.5,
        MENU_SWITCH_PILL_WIDTH,
        MENU_SWITCH_PILL_HEIGHT,
    )
}

#[must_use]
fn items_have_icon_column(items: &[MenuItem]) -> bool {
    items
        .iter()
        .any(|it| !it.separator && it.widget_icon != WidgetIcon::None)
}

#[must_use]
pub fn measure_menu_width(items: &[MenuItem], min_width: f32, max_width: f32) -> f32 {
    let min_w = min_width.max(1.0);
    let max_w = max_width.max(min_w);
    let indicator_advance = if items_have_indicator_column(items) {
        MENU_INDICATOR_ADVANCE
    } else {
        0.0
    };
    let icon_advance = if items_have_icon_column(items) {
        MENU_ICON_SIZE + MENU_ICON_GAP
    } else {
        0.0
    };
    let base_horizontal = MENU_PANEL_PADDING * 2.0 + 24.0 + indicator_advance + icon_advance;
    let max_shortcut_w = measure_shortcut_column_width(
        items.iter().filter_map(|item| {
            if item.separator || item.slider.is_some() || item.is_switch || item.has_submenu() {
                None
            } else {
                item.effective_shortcut_spec()
            }
        }),
        KeyDisplayDialect::host_default(),
        KbdSize::Xs,
        KbdVariant::Plain,
        None,
    );

    let mut width = min_w;
    for item in items {
        if item.separator {
            continue;
        }
        let label_w: f32 = item
            .label
            .chars()
            .map(|ch| if ch.is_ascii() { 7.6 } else { 14.0 })
            .sum();
        let trailing_w = if let Some(spec) = item.slider.as_ref() {
            let text = spec.display_trailing_text(item.disabled);
            let tw: f32 = text
                .chars()
                .map(|ch| if ch.is_ascii() { 6.8 } else { 12.0 })
                .sum();
            24.0 + tw
        } else if item.is_switch {
            MENU_SWITCH_PILL_WIDTH + MENU_SWITCH_PILL_GAP
        } else if item.has_submenu() {
            28.0
        } else if item.effective_shortcut_spec().is_some() {
            24.0 + max_shortcut_w
        } else if !item.shortcut.is_empty() {
            let sc_w: f32 = item
                .shortcut
                .chars()
                .map(|ch| if ch.is_ascii() { 6.8 } else { 12.0 })
                .sum();
            24.0 + sc_w
        } else {
            8.0
        };
        let mut row_w = base_horizontal + label_w + trailing_w;
        if item.slider.is_some() {
            row_w = row_w.max(MENU_SLIDER_MIN_WIDTH);
        }
        if row_w > width {
            width = row_w;
        }
    }
    width.clamp(min_w, max_w)
}

#[must_use]
pub fn measure_quick_action_label_width(label: &str) -> f32 {
    label
        .chars()
        .map(|ch| {
            if ch.is_ascii() {
                MENU_QUICK_ACTION_LABEL_SIZE * 0.58
            } else {
                MENU_QUICK_ACTION_LABEL_SIZE
            }
        })
        .sum()
}

#[derive(Clone, Debug, Default)]
pub struct MenuItemRenderRow<'a> {
    pub label_glyphs: &'a [GlyphQuad],
    pub shortcut_glyphs: &'a [GlyphQuad],
    pub phase: PointerPhase,
}

#[derive(Clone, Debug, Default)]
pub struct MenuQuickActionRender<'a> {
    pub label_glyphs: &'a [GlyphQuad],
    pub phase: PointerPhase,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuQuickAction {
    pub id: MenuItemId,
    pub label: String,
    pub icon: WidgetIcon,
    pub enabled: bool,
    pub tooltip: Option<String>,
}

impl MenuQuickAction {
    #[must_use]
    pub fn new(id: impl Into<MenuItemId>, label: impl Into<String>, icon: WidgetIcon) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon,
            enabled: true,
            tooltip: None,
        }
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MenuItemId(pub String);

impl MenuItemId {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for MenuItemId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for MenuItemId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl core::fmt::Display for MenuItemId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SegmentOption {
    pub value: String,
    pub label: String,
    pub widget_icon: WidgetIcon,
}

impl SegmentOption {
    #[must_use]
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            widget_icon: WidgetIcon::None,
        }
    }

    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = icon;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuSliderSpec {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub value: f32,
    pub value_label: Option<String>,
    pub disabled_hint: Option<String>,
}

impl MenuSliderSpec {
    #[must_use]
    pub fn normalized_bounds(&self) -> (f32, f32) {
        (self.min.min(self.max), self.max.max(self.min))
    }

    #[must_use]
    pub fn quantize(&self, raw: f32) -> f32 {
        let (lo, hi) = self.normalized_bounds();
        let clamped = raw.clamp(lo, hi);
        if self.step > 0.0 && self.step.is_finite() {
            let steps = ((clamped - lo) / self.step).round();
            (lo + steps * self.step).clamp(lo, hi)
        } else {
            clamped
        }
    }

    #[must_use]
    pub fn ratio(&self) -> f32 {
        let (lo, hi) = self.normalized_bounds();
        let span = hi - lo;
        if span.abs() < f32::EPSILON {
            0.0
        } else {
            ((self.value - lo) / span).clamp(0.0, 1.0)
        }
    }

    #[must_use]
    pub fn step_delta(&self, direction: i32) -> f32 {
        let (lo, hi) = self.normalized_bounds();
        let delta = if self.step > 0.0 && self.step.is_finite() {
            self.step
        } else {
            (hi - lo) * 0.01
        };
        self.quantize(self.value + delta * direction as f32)
    }

    #[must_use]
    pub fn value_from_track_x(&self, track: Rect, pointer_x: f32) -> f32 {
        let (lo, hi) = self.normalized_bounds();
        let ratio = if track.size.x.abs() < f32::EPSILON {
            0.0
        } else {
            ((pointer_x - track.origin.x) / track.size.x).clamp(0.0, 1.0)
        };
        self.quantize(lo + ratio * (hi - lo))
    }

    #[must_use]
    pub fn display_trailing_text(&self, disabled: bool) -> String {
        if disabled {
            if let Some(hint) = self.disabled_hint.as_deref().filter(|s| !s.is_empty()) {
                return hint.to_owned();
            }
        }
        if let Some(label) = self.value_label.as_deref() {
            return label.to_owned();
        }
        if self.step >= 1.0 && (self.step - self.step.round()).abs() < 1e-4 {
            format!("{:.0}", self.value.round())
        } else if self.step >= 0.1 && (self.step * 10.0 - (self.step * 10.0).round()).abs() < 1e-3 {
            format!("{:.1}", self.value)
        } else {
            format!("{:.2}", self.value)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub id: Option<MenuItemId>,
    pub label: String,
    pub shortcut: String,
    pub shortcut_spec: Option<ShortcutDisplaySpec>,
    pub command_id: Option<CommandId>,
    pub disabled: bool,
    pub separator: bool,
    pub selected: bool,
    pub danger: bool,
    pub widget_icon: WidgetIcon,
    pub checked: Option<bool>,
    pub radio: Option<bool>,
    pub is_switch: bool,
    pub keep_open: bool,
    pub segments: Option<Vec<SegmentOption>>,
    pub active_segment: Option<String>,
    pub slider: Option<MenuSliderSpec>,
    pub tooltip: Option<String>,
    pub submenu: Option<Vec<MenuItem>>,
    pub loading: bool,
    pub lazy_submenu: bool,
}

impl MenuItem {
    #[must_use]
    pub fn action(label: impl Into<String>) -> Self {
        Self {
            id: None,
            label: label.into(),
            shortcut: String::new(),
            shortcut_spec: None,
            command_id: None,
            disabled: false,
            separator: false,
            selected: false,
            danger: false,
            widget_icon: WidgetIcon::None,
            checked: None,
            radio: None,
            is_switch: false,
            keep_open: false,
            segments: None,
            active_segment: None,
            slider: None,
            tooltip: None,
            submenu: None,
            loading: false,
            lazy_submenu: false,
        }
    }

    #[must_use]
    pub fn radio(label: impl Into<String>, checked: bool) -> Self {
        Self::action(label).with_radio(checked)
    }

    #[must_use]
    pub fn switch(id: impl Into<MenuItemId>, label: impl Into<String>, checked: bool) -> Self {
        Self {
            id: Some(id.into()),
            label: label.into(),
            shortcut: String::new(),
            shortcut_spec: None,
            command_id: None,
            disabled: false,
            separator: false,
            selected: false,
            danger: false,
            widget_icon: WidgetIcon::None,
            checked: Some(checked),
            radio: None,
            is_switch: true,
            keep_open: true,
            segments: None,
            active_segment: None,
            slider: None,
            tooltip: None,
            submenu: None,
            loading: false,
            lazy_submenu: false,
        }
    }

    #[must_use]
    pub fn segment(
        id: impl Into<MenuItemId>,
        label: impl Into<String>,
        options: Vec<SegmentOption>,
        active_value: impl Into<String>,
    ) -> Self {
        Self {
            id: Some(id.into()),
            label: label.into(),
            shortcut: String::new(),
            shortcut_spec: None,
            command_id: None,
            disabled: false,
            separator: false,
            selected: false,
            danger: false,
            widget_icon: WidgetIcon::None,
            checked: None,
            radio: None,
            is_switch: false,
            keep_open: true,
            segments: Some(options),
            active_segment: Some(active_value.into()),
            slider: None,
            tooltip: None,
            submenu: None,
            loading: false,
            lazy_submenu: false,
        }
    }

    #[must_use]
    pub fn slider(
        id: impl Into<MenuItemId>,
        label: impl Into<String>,
        min: f32,
        max: f32,
        step: f32,
        value: f32,
    ) -> Self {
        let mut spec = MenuSliderSpec {
            min,
            max,
            step: step.max(0.0),
            value,
            value_label: None,
            disabled_hint: None,
        };
        spec.value = spec.quantize(value);
        Self {
            id: Some(id.into()),
            label: label.into(),
            shortcut: String::new(),
            shortcut_spec: None,
            command_id: None,
            disabled: false,
            separator: false,
            selected: false,
            danger: false,
            widget_icon: WidgetIcon::None,
            checked: None,
            radio: None,
            is_switch: false,
            keep_open: true,
            segments: None,
            active_segment: None,
            slider: Some(spec),
            tooltip: None,
            submenu: None,
            loading: false,
            lazy_submenu: false,
        }
    }

    #[must_use]
    pub fn separator() -> Self {
        Self {
            id: None,
            label: String::new(),
            shortcut: String::new(),
            shortcut_spec: None,
            command_id: None,
            disabled: true,
            separator: true,
            selected: false,
            danger: false,
            widget_icon: WidgetIcon::None,
            checked: None,
            radio: None,
            is_switch: false,
            keep_open: false,
            segments: None,
            active_segment: None,
            slider: None,
            tooltip: None,
            submenu: None,
            loading: false,
            lazy_submenu: false,
        }
    }

    #[must_use]
    pub fn loading_placeholder(id: impl Into<MenuItemId>, label: impl Into<String>) -> Self {
        Self {
            id: Some(id.into()),
            label: label.into(),
            shortcut: String::new(),
            shortcut_spec: None,
            command_id: None,
            disabled: true,
            separator: false,
            selected: false,
            danger: false,
            widget_icon: WidgetIcon::Source(IconSource::animated(
                AnimatedIconPreset::Spinner,
                0.25,
            )),
            checked: None,
            radio: None,
            is_switch: false,
            keep_open: true,
            segments: None,
            active_segment: None,
            slider: None,
            tooltip: None,
            submenu: None,
            loading: true,
            lazy_submenu: false,
        }
    }

    #[must_use]
    pub fn with_id(mut self, id: impl Into<MenuItemId>) -> Self {
        self.id = Some(id.into());
        self
    }

    #[must_use]
    pub fn keep_open(mut self, keep_open: bool) -> Self {
        self.keep_open = keep_open;
        self
    }

    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    #[must_use]
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    #[must_use]
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        let raw = shortcut.into();
        self.shortcut_spec = parse_shortcut_str(&raw)
            .ok()
            .filter(|spec| !spec.is_empty());
        self.shortcut = raw;
        self
    }

    #[must_use]
    pub fn with_shortcut_spec(mut self, spec: ShortcutDisplaySpec) -> Self {
        if spec.is_empty() {
            self.shortcut.clear();
            self.shortcut_spec = None;
        } else {
            self.shortcut = spec.plain_text(KeyDisplayDialect::host_default());
            self.shortcut_spec = Some(spec);
        }
        self
    }

    #[must_use]
    pub fn with_command_id(mut self, command_id: CommandId) -> Self {
        self.command_id = Some(command_id);
        self
    }

    #[must_use]
    pub fn effective_shortcut_spec(&self) -> Option<ShortcutDisplaySpec> {
        if let Some(spec) = self.shortcut_spec.as_ref().filter(|s| !s.is_empty()) {
            return Some(spec.clone());
        }
        if !self.shortcut.trim().is_empty() {
            return parse_shortcut_str(&self.shortcut)
                .ok()
                .filter(|spec| !spec.is_empty());
        }
        None
    }

    pub fn sync_shortcut(&mut self, registry: &CommandRegistry, overrides: &KeymapOverrides) {
        if let Some(ref cid) = self.command_id {
            self.shortcut_spec = registry.display_spec_for(cid, overrides);
            self.shortcut = self
                .shortcut_spec
                .as_ref()
                .map(|spec| spec.plain_text(KeyDisplayDialect::host_default()))
                .unwrap_or_default();
        }
        if let Some(sub) = self.submenu.as_mut() {
            for item in sub {
                item.sync_shortcut(registry, overrides);
            }
        }
    }

    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = icon;
        self
    }

    #[must_use]
    pub fn with_icon(self, icon: WidgetIcon) -> Self {
        self.with_widget_icon(icon)
    }

    #[must_use]
    pub fn with_value_label(mut self, label: impl Into<String>) -> Self {
        if let Some(spec) = self.slider.as_mut() {
            spec.value_label = Some(label.into());
        }
        self
    }

    #[must_use]
    pub fn with_disabled_hint(mut self, hint: impl Into<String>) -> Self {
        if let Some(spec) = self.slider.as_mut() {
            spec.disabled_hint = Some(hint.into());
        }
        self
    }

    #[must_use]
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    #[must_use]
    pub fn with_radio(mut self, checked: bool) -> Self {
        self.radio = Some(checked);
        self
    }

    #[must_use]
    pub fn with_submenu(mut self, items: Vec<MenuItem>) -> Self {
        self.submenu = Some(items);
        self
    }

    #[must_use]
    pub const fn with_lazy_submenu(mut self, lazy: bool) -> Self {
        self.lazy_submenu = lazy;
        self
    }

    #[must_use]
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn is_slider(&self) -> bool {
        self.slider.is_some()
    }

    #[must_use]
    pub const fn slider_spec(&self) -> Option<&MenuSliderSpec> {
        self.slider.as_ref()
    }

    #[must_use]
    pub const fn is_loading(&self) -> bool {
        self.loading
    }

    #[must_use]
    pub fn selectable(&self) -> bool {
        !self.disabled && !self.separator && !self.loading
    }

    #[must_use]
    pub fn has_submenu(&self) -> bool {
        self.lazy_submenu || self.submenu.as_ref().is_some_and(|items| !items.is_empty())
    }

    #[must_use]
    pub fn needs_lazy_submenu_load(&self) -> bool {
        self.lazy_submenu && self.submenu.as_ref().is_none_or(Vec::is_empty)
    }

    #[must_use]
    pub fn is_leaf(&self) -> bool {
        !self.separator && !self.has_submenu()
    }

    #[must_use]
    pub fn is_keep_open(&self) -> bool {
        self.keep_open || self.is_switch || self.segments.is_some() || self.slider.is_some()
    }
}

#[must_use]
pub fn find_menu_item_by_id<'a>(items: &'a [MenuItem], id: &str) -> Option<&'a MenuItem> {
    for item in items {
        if item
            .id
            .as_ref()
            .is_some_and(|item_id| item_id.as_str() == id)
        {
            return Some(item);
        }
        if let Some(sub) = item.submenu.as_deref() {
            if let Some(found) = find_menu_item_by_id(sub, id) {
                return Some(found);
            }
        }
    }
    None
}

#[must_use]
pub fn find_menu_item_path_by_id(items: &[MenuItem], id: &str) -> Option<Vec<usize>> {
    fn walk(items: &[MenuItem], id: &str, prefix: &mut Vec<usize>) -> Option<Vec<usize>> {
        for (idx, item) in items.iter().enumerate() {
            prefix.push(idx);
            if item
                .id
                .as_ref()
                .is_some_and(|item_id| item_id.as_str() == id)
            {
                return Some(prefix.clone());
            }
            if let Some(sub) = item.submenu.as_deref() {
                if let Some(found) = walk(sub, id, prefix) {
                    return Some(found);
                }
            }
            prefix.pop();
        }
        None
    }
    let mut prefix = Vec::new();
    walk(items, id, &mut prefix)
}

#[must_use]
pub fn find_menu_item_by_path<'a>(items: &'a [MenuItem], path: &[usize]) -> Option<&'a MenuItem> {
    let (&first, rest) = path.split_first()?;
    let item = items.get(first)?;
    if rest.is_empty() {
        Some(item)
    } else {
        find_menu_item_by_path(item.submenu.as_deref()?, rest)
    }
}

#[must_use]
pub fn find_menu_item_by_path_mut<'a>(
    items: &'a mut [MenuItem],
    path: &[usize],
) -> Option<&'a mut MenuItem> {
    let (&first, rest) = path.split_first()?;
    let item = items.get_mut(first)?;
    if rest.is_empty() {
        Some(item)
    } else {
        find_menu_item_by_path_mut(item.submenu.as_deref_mut()?, rest)
    }
}

pub fn set_menu_item_slider_value_by_id(
    items: &mut [MenuItem],
    id: &str,
    value: f32,
) -> Option<f32> {
    for item in items {
        if item
            .id
            .as_ref()
            .is_some_and(|item_id| item_id.as_str() == id)
        {
            if let Some(spec) = item.slider.as_mut() {
                let quantized = spec.quantize(value);
                spec.value = quantized;
                return Some(quantized);
            }
            return None;
        }
        if let Some(sub) = item.submenu.as_deref_mut() {
            if let Some(quantized) = set_menu_item_slider_value_by_id(sub, id, value) {
                return Some(quantized);
            }
        }
    }
    None
}

pub fn set_menu_item_checked_by_id(items: &mut [MenuItem], id: &str, checked: bool) -> bool {
    for item in items {
        if item
            .id
            .as_ref()
            .is_some_and(|item_id| item_id.as_str() == id)
        {
            item.checked = Some(checked);
            return true;
        }
        if let Some(sub) = item.submenu.as_deref_mut() {
            if set_menu_item_checked_by_id(sub, id, checked) {
                return true;
            }
        }
    }
    false
}

pub fn set_menu_item_segment_by_id(
    items: &mut [MenuItem],
    id: &str,
    value: impl Into<String>,
) -> bool {
    let val = value.into();
    fn walk(items: &mut [MenuItem], id: &str, val: &str) -> bool {
        for item in items {
            if item
                .id
                .as_ref()
                .is_some_and(|item_id| item_id.as_str() == id)
                && item
                    .segments
                    .as_ref()
                    .is_some_and(|opts| opts.iter().any(|opt| opt.value == val))
            {
                item.active_segment = Some(val.to_owned());
                return true;
            }
            if let Some(sub) = item.submenu.as_deref_mut() {
                if walk(sub, id, val) {
                    return true;
                }
            }
        }
        false
    }
    walk(items, id, &val)
}

#[must_use]
pub fn sanitize_menu_separators(items: Vec<MenuItem>) -> Vec<MenuItem> {
    let mut out: Vec<MenuItem> = Vec::with_capacity(items.len());
    for mut item in items {
        if let Some(sub) = item.submenu.take() {
            let cleaned = sanitize_menu_separators(sub);
            if !cleaned.is_empty() {
                item.submenu = Some(cleaned);
            }
        }
        if item.separator {
            if out.is_empty() || out.last().is_some_and(|prev| prev.separator) {
                continue;
            }
            out.push(item);
        } else {
            out.push(item);
        }
    }
    while out.last().is_some_and(|item| item.separator) {
        out.pop();
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuDesc {
    pub rect: Rect,
    pub quick_actions: Vec<MenuQuickAction>,
    pub items: Vec<MenuItem>,
    pub item_height: f32,
    pub radius: f32,
    pub z: u16,
    pub viewport: Option<Rect>,
    panel_padding: f32,
    item_padding_x: f32,
    compact_separators: bool,
    backdrop_blur: f32,
    pub surface_override: Option<SurfaceOverride>,
    pub style_patch: StylePatch,
    pub motion: OverlayMotionKind,
    pub footer: Option<MenuFooter>,
}

impl MenuDesc {
    #[must_use]
    pub fn new(rect: Rect, items: Vec<MenuItem>) -> Self {
        Self {
            rect,
            quick_actions: Vec::new(),
            items,
            item_height: MENU_ITEM_HEIGHT,
            radius: MENU_RADIUS,
            z: 905,
            viewport: None,
            panel_padding: 0.0,
            item_padding_x: 10.0,
            compact_separators: false,
            backdrop_blur: MENU_BACKDROP_BLUR,
            surface_override: None,
            style_patch: StylePatch::EMPTY,
            motion: OverlayMotionKind::None,
            footer: None,
        }
    }

    #[must_use]
    pub fn context_menu(rect: Rect, items: Vec<MenuItem>) -> Self {
        Self {
            rect,
            quick_actions: Vec::new(),
            items,
            item_height: CONTEXT_MENU_ITEM_HEIGHT,
            radius: MENU_RADIUS,
            z: 905,
            viewport: None,
            panel_padding: MENU_PANEL_PADDING,
            item_padding_x: 10.0,
            compact_separators: true,
            backdrop_blur: MENU_BACKDROP_BLUR,
            surface_override: None,
            style_patch: StylePatch::EMPTY,
            motion: OverlayMotionKind::None,
            footer: None,
        }
    }

    #[must_use]
    pub fn with_footer(mut self, footer: MenuFooter) -> Self {
        self.footer = Some(footer);
        self
    }

    #[must_use]
    pub fn with_footer_opt(mut self, footer: Option<MenuFooter>) -> Self {
        self.footer = footer;
        self
    }

    #[must_use]
    pub fn with_quick_actions(mut self, actions: Vec<MenuQuickAction>) -> Self {
        self.quick_actions = actions;
        self
    }

    #[must_use]
    pub fn with_item_height(mut self, height: f32) -> Self {
        self.item_height = height.max(1.0);
        self
    }

    #[must_use]
    pub const fn panel_padding(&self) -> f32 {
        self.panel_padding
    }

    #[must_use]
    pub const fn effective_panel_padding(&self) -> f32 {
        if self.panel_padding > 0.0 {
            self.panel_padding
        } else {
            MENU_PANEL_PADDING
        }
    }

    #[must_use]
    pub const fn item_padding_x(&self) -> f32 {
        self.item_padding_x
    }

    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    #[must_use]
    pub fn with_panel_padding(mut self, padding: f32) -> Self {
        self.panel_padding = padding.max(0.0);
        self
    }

    #[must_use]
    pub fn with_item_padding_x(mut self, padding_x: f32) -> Self {
        self.item_padding_x = padding_x.max(0.0);
        self
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn with_density(mut self, density: unbound_theme::ResolvedDensity) -> Self {
        self.item_height = (density.control_height + 4.0).max(24.0);
        self.panel_padding = (density.card_padding * 0.25).clamp(3.0, 8.0);
        self.item_padding_x = (density.control_padding_x - 2.0).max(6.0);
        self
    }

    #[must_use]
    pub fn apply_resolved_theme(mut self, theme: &unbound_theme::ResolvedTheme) -> Self {
        self = self.with_density(theme.density);
        let theme_patch = StylePatch::from_resolved(
            theme.widget_style(unbound_theme::ThemeWidgetKind::ContextMenu),
        );
        let effective = self.style_patch.merge(theme_patch);
        self.radius = effective
            .radius
            .unwrap_or(theme.metrics.panel_outer_radius)
            .max(0.0);
        if let Some(height) = effective.height {
            self.item_height = height.max(1.0);
        }
        if let Some(padding_y) = effective.padding_y {
            self.panel_padding = padding_y.max(0.0);
        }
        if let Some(padding_x) = effective.padding_x {
            self.item_padding_x = padding_x.max(0.0);
        }
        self.style_patch = effective;
        self
    }

    #[must_use]
    pub const fn backdrop_blur(&self) -> f32 {
        self.backdrop_blur
    }

    #[must_use]
    pub fn with_backdrop_blur(mut self, blur: f32) -> Self {
        self.backdrop_blur = blur.max(0.0);
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn with_motion(mut self, motion: OverlayMotionKind) -> Self {
        self.motion = motion;
        self
    }

    #[must_use]
    pub fn backdrop_request(&self, node: u64) -> Option<crate::overlay::BackdropRequest> {
        crate::overlay::BackdropRequest::new(node, self.rect, self.backdrop_blur)
            .map(|req| req.with_corner_radius(self.radius).with_z(self.z))
    }

    #[must_use]
    fn row_height(&self, item: &MenuItem) -> f32 {
        if item.separator && self.compact_separators {
            MENU_SEPARATOR_HEIGHT
        } else if item.slider.is_some() {
            MENU_SLIDER_ITEM_HEIGHT.max(self.item_height)
        } else {
            self.item_height
        }
    }

    pub fn sync_shortcuts(&mut self, registry: &CommandRegistry, overrides: &KeymapOverrides) {
        for item in &mut self.items {
            item.sync_shortcut(registry, overrides);
        }
    }

    #[must_use]
    pub fn find_by_id(&self, id: &str) -> Option<&MenuItem> {
        find_menu_item_by_id(&self.items, id)
    }

    #[must_use]
    pub fn item_at_path(&self, path: &[usize]) -> Option<&MenuItem> {
        find_menu_item_by_path(&self.items, path)
    }

    #[must_use]
    pub fn has_indicator_column(&self) -> bool {
        items_have_indicator_column(&self.items)
    }

    #[must_use]
    pub fn has_icon_column(&self) -> bool {
        items_have_icon_column(&self.items)
    }

    #[must_use]
    pub fn label_inset_x(&self) -> f32 {
        let indicator_advance = if self.has_indicator_column() {
            MENU_INDICATOR_ADVANCE
        } else {
            0.0
        };
        let icon_advance = if self.has_icon_column() {
            MENU_ICON_SIZE + MENU_ICON_GAP
        } else {
            0.0
        };
        self.item_padding_x + indicator_advance + icon_advance
    }

    #[must_use]
    pub fn quick_bar_height(&self) -> f32 {
        if self.quick_actions.is_empty() {
            0.0
        } else if self.items.is_empty() {
            MENU_QUICK_BAR_HEIGHT
        } else {
            MENU_QUICK_BAR_HEIGHT + MENU_SEPARATOR_HEIGHT
        }
    }

    #[must_use]
    pub fn quick_bar_rect(&self) -> Option<Rect> {
        if self.quick_actions.is_empty() {
            return None;
        }
        let pad_x = self.effective_panel_padding();
        Some(Rect::new(
            self.rect.origin.x + pad_x,
            self.rect.origin.y + self.panel_padding,
            (self.rect.width() - pad_x * 2.0).max(0.0),
            MENU_QUICK_BAR_HEIGHT,
        ))
    }

    #[must_use]
    pub fn quick_action_rect(&self, index: usize) -> Option<Rect> {
        let count = self.quick_actions.len();
        if index >= count {
            return None;
        }
        let bar = self.quick_bar_rect()?;
        let cell_w = bar.width() / count as f32;
        Some(Rect::new(
            bar.origin.x + cell_w * index as f32,
            bar.origin.y,
            cell_w,
            bar.height(),
        ))
    }

    #[must_use]
    pub fn quick_action_at(&self, point: unbound_math::Vec2) -> Option<usize> {
        self.quick_action_at_offset(point, unbound_math::Vec2::ZERO)
    }

    #[must_use]
    pub fn quick_action_at_offset(
        &self,
        point: unbound_math::Vec2,
        offset: unbound_math::Vec2,
    ) -> Option<usize> {
        if !self.list_viewport_rect().contains_point(point) || self.quick_actions.is_empty() {
            return None;
        }
        let adjusted = unbound_math::Vec2::new(point.x, point.y + offset.y);
        (0..self.quick_actions.len()).find(|&index| {
            self.quick_action_rect(index)
                .is_some_and(|r| r.contains_point(adjusted))
        })
    }

    #[must_use]
    pub fn footer_height(&self) -> f32 {
        if self.footer.as_ref().is_some_and(MenuFooter::is_active) {
            MENU_FOOTER_DIVIDER_HEIGHT + MENU_FOOTER_HEIGHT
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn footer_divider_rect(&self) -> Option<Rect> {
        if !self.footer.as_ref().is_some_and(MenuFooter::is_active) {
            return None;
        }
        let divider_y = (self.rect.max().y - MENU_FOOTER_HEIGHT - MENU_FOOTER_DIVIDER_HEIGHT)
            .max(self.rect.origin.y);
        Some(Rect::new(
            self.rect.origin.x,
            divider_y,
            self.rect.width(),
            MENU_FOOTER_DIVIDER_HEIGHT,
        ))
    }

    #[must_use]
    pub fn footer_rect(&self) -> Option<Rect> {
        let divider = self.footer_divider_rect()?;
        let y = divider.max().y;
        let h = (self.rect.max().y - y).clamp(0.0, MENU_FOOTER_HEIGHT);
        Some(Rect::new(self.rect.origin.x, y, self.rect.width(), h))
    }

    #[must_use]
    pub fn footer_keyboard_rect(&self) -> Option<Rect> {
        let footer = self.footer.as_ref().filter(|f| f.is_active())?;
        if footer.shortcuts.is_empty() {
            return None;
        }
        let footer_rect = self.footer_rect()?;
        if footer_rect.width() <= 0.0 || footer_rect.height() <= 0.0 {
            return None;
        }
        let btn = MENU_FOOTER_KEYBOARD_BUTTON_SIZE;
        Some(Rect::new(
            (footer_rect.max().x - btn - 6.0).max(footer_rect.origin.x + 4.0),
            footer_rect.origin.y + (footer_rect.height() - btn) * 0.5,
            btn,
            btn,
        ))
    }

    #[must_use]
    pub fn list_viewport_rect(&self) -> Rect {
        let footer_h = self.footer_height();
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.width(),
            (self.rect.height() - footer_h).max(0.0),
        )
    }

    #[must_use]
    pub fn list_content_height(&self) -> f32 {
        let rows_h: f32 = self.items.iter().map(|item| self.row_height(item)).sum();
        self.panel_padding * 2.0 + self.quick_bar_height() + rows_h
    }

    #[must_use]
    pub fn content_height(&self) -> f32 {
        self.list_content_height() + self.footer_height()
    }

    pub fn place_adaptive(
        &mut self,
        anchor: Rect,
        viewport: Rect,
        placement: crate::overlay::PopupPlacement,
        margin: f32,
    ) -> bool {
        let content_h = self.content_height();
        let width = self.rect.width().max(1.0);
        let min_h =
            (self.item_height * 3.0 + self.panel_padding * 2.0 + self.footer_height())
                .min(content_h);
        let placed = crate::overlay::place_adaptive_popup(
            anchor,
            unbound_math::Vec2::new(width, content_h),
            unbound_math::Vec2::new(width, min_h),
            viewport,
            placement,
            margin,
        );
        self.rect = placed.rect;
        self.viewport = Some(viewport);
        content_h > self.rect.height() + f32::EPSILON
    }

    pub fn clamp_height(&mut self) -> bool {
        let content_h = self.content_height();
        let overflow = content_h > self.rect.height() + f32::EPSILON;
        let Some(viewport) = self.viewport else {
            return overflow;
        };
        let margin =
            if self.rect.origin.y >= viewport.origin.y + crate::overlay::TOOLTIP_VIEWPORT_MARGIN {
                crate::overlay::TOOLTIP_VIEWPORT_MARGIN.min(viewport.height().max(0.0) * 0.5)
            } else {
                0.0
            };
        let safe_top = viewport.origin.y + margin;
        let safe_bottom = (viewport.max().y - margin).max(safe_top);
        let safe_h = (safe_bottom - safe_top).max(0.0);
        let avail_below = (safe_bottom - self.rect.origin.y).max(0.0);
        let avail_above = (self.rect.origin.y - safe_top).max(0.0);

        if content_h <= avail_below + f32::EPSILON {
            if self.rect.height() < content_h {
                self.rect = Rect::new(
                    self.rect.origin.x,
                    self.rect.origin.y,
                    self.rect.width(),
                    content_h,
                );
            }
            return false;
        }
        if content_h <= avail_above + f32::EPSILON {
            let y = (self.rect.origin.y - content_h).max(safe_top);
            self.rect = Rect::new(self.rect.origin.x, y, self.rect.width(), content_h);
            return false;
        }
        let min_h = (self.item_height + self.footer_height()).min(content_h);
        if avail_above > avail_below && avail_above >= min_h {
            let h = avail_above.min(content_h);
            let y = (self.rect.origin.y - h).max(safe_top);
            self.rect = Rect::new(self.rect.origin.x, y, self.rect.width(), h);
        } else if avail_below >= min_h {
            let h = avail_below.min(content_h);
            self.rect = Rect::new(self.rect.origin.x, self.rect.origin.y, self.rect.width(), h);
        } else {
            let h = safe_h
                .min(content_h)
                .max(min_h.min(viewport.height().max(0.0)));
            let y = self
                .rect
                .origin
                .y
                .clamp(safe_top, (safe_bottom - h).max(safe_top));
            self.rect = Rect::new(self.rect.origin.x, y, self.rect.width(), h);
        }
        content_h > self.rect.height() + f32::EPSILON
    }

    #[must_use]
    pub fn items_at(&self, path: &[usize]) -> Option<&[MenuItem]> {
        let mut level: &[MenuItem] = &self.items;
        for &index in path {
            level = level.get(index)?.submenu.as_deref()?;
        }
        Some(level)
    }

    #[must_use]
    pub fn item_rect(&self, index: usize) -> Rect {
        let mut y = self.rect.origin.y + self.panel_padding + self.quick_bar_height();
        for item in self.items.iter().take(index) {
            y += self.row_height(item);
        }
        let h = self
            .items
            .get(index)
            .map_or(self.item_height, |item| self.row_height(item));
        Rect::new(self.rect.origin.x, y, self.rect.width(), h)
    }

    #[must_use]
    pub fn item_at(&self, point: unbound_math::Vec2) -> Option<usize> {
        self.item_at_offset(point, unbound_math::Vec2::ZERO)
    }

    #[must_use]
    pub fn item_at_offset(
        &self,
        point: unbound_math::Vec2,
        offset: unbound_math::Vec2,
    ) -> Option<usize> {
        if !self.list_viewport_rect().contains_point(point) {
            return None;
        }
        let local_y =
            point.y - self.rect.origin.y + offset.y - self.panel_padding - self.quick_bar_height();
        if local_y < 0.0 {
            return None;
        }
        let mut cursor_y = 0.0;
        for (index, item) in self.items.iter().enumerate() {
            let h = self.row_height(item);
            if local_y < cursor_y + h {
                return Some(index);
            }
            cursor_y += h;
        }
        None
    }

    #[must_use]
    pub fn slider_track_rect_in_row(&self, row: Rect) -> Rect {
        let pad_x = self.effective_panel_padding();
        let pill_left = row.origin.x + pad_x;
        let pill_right = row.max().x - pad_x;
        let half_thumb = MENU_SLIDER_THUMB_SIZE * 0.5;
        let track_left = pill_left + self.item_padding_x + half_thumb;
        let track_right = (pill_right - self.item_padding_x - half_thumb).max(track_left);
        let lower_band_h =
            (row.size.y - MENU_SLIDER_HEADER_HEIGHT - 2.0).max(MENU_SLIDER_TRACK_HEIGHT);
        let track_center_y = row.origin.y + MENU_SLIDER_HEADER_HEIGHT + lower_band_h * 0.5;
        Rect::new(
            track_left,
            track_center_y - MENU_SLIDER_TRACK_HEIGHT * 0.5,
            (track_right - track_left).max(0.0),
            MENU_SLIDER_TRACK_HEIGHT,
        )
    }

    #[must_use]
    pub fn slider_track_rect_at(&self, index: usize, scroll_offset_y: f32) -> Option<Rect> {
        let item = self.items.get(index)?;
        item.slider.as_ref()?;
        let row = self
            .item_rect(index)
            .translate(unbound_math::Vec2::new(0.0, -scroll_offset_y));
        Some(self.slider_track_rect_in_row(row))
    }

    #[must_use]
    pub fn slider_value_from_pointer_x(
        &self,
        index: usize,
        scroll_offset_y: f32,
        pointer_x: f32,
    ) -> Option<f32> {
        let spec = self.items.get(index)?.slider.as_ref()?;
        let track = self.slider_track_rect_at(index, scroll_offset_y)?;
        Some(spec.value_from_track_x(track, pointer_x))
    }

    #[must_use]
    pub fn item_a11y(&self, index: usize) -> Option<A11yNode> {
        let item = self.items.get(index)?;
        let rect = self.item_rect(index);
        if item.separator {
            return Some(A11yNode::new(Role::Splitter, "", rect));
        }
        let role = if item.slider.is_some() {
            Role::Slider
        } else if item.checked.is_some() {
            Role::MenuItemCheckBox
        } else if item.radio.is_some() {
            Role::MenuItemRadio
        } else {
            Role::MenuItem
        };
        let label = if item.label.is_empty() {
            "Menu item".to_owned()
        } else {
            item.label.clone()
        };
        let mut node = A11yNode::new(role, label, rect)
            .clickable()
            .disabled(item.disabled)
            .selected(item.selected || item.radio == Some(true));
        if let Some(checked) = item.checked {
            node = node.with_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            });
        }
        if let Some(spec) = item.slider.as_ref() {
            node = node
                .with_value(
                    spec.value_label
                        .clone()
                        .unwrap_or_else(|| format!("{}", spec.value)),
                )
                .with_numeric_value(f64::from(spec.value))
                .with_numeric_range(
                    f64::from(spec.min),
                    f64::from(spec.max),
                    (spec.step > 0.0).then_some(f64::from(spec.step)),
                );
            node.actions.insert(A11yAction::Increment);
            node.actions.insert(A11yAction::Decrement);
            node.actions.insert(A11yAction::SetValue);
        }
        if item.submenu.is_some() || item.lazy_submenu {
            node = node.expanded(false);
            node.actions.insert(A11yAction::Expand);
            node.actions.insert(A11yAction::Collapse);
        }
        Some(node)
    }
}

#[derive(Clone, Debug, Default)]
pub struct MenuState {
    pub highlighted: Option<usize>,
    pub open_path: Vec<usize>,
    pub scroll: Option<ScrollState>,
    pub scrollbar_hovered: bool,
    pub scrollbar_drag: Option<(f32, f32)>,
}

impl PartialEq for MenuState {
    fn eq(&self, other: &Self) -> bool {
        self.highlighted == other.highlighted && self.open_path == other.open_path
    }
}

impl Eq for MenuState {}

fn matches_typeahead_initial(first: char, needle: char, pinyin_cfg: PinyinConfig) -> bool {
    if first.to_lowercase().next() == Some(needle) {
        return true;
    }
    if !needle.is_ascii_lowercase() {
        return false;
    }
    let readings = PinyinMatcher::readings(first);
    if readings.is_empty() {
        return false;
    }
    readings.iter().any(|&syllable| {
        (pinyin_cfg.enable_full_initials && syllable.starts_with(needle))
            || (pinyin_cfg.enable_shuangpin_initials
                && pinyin_cfg.shuangpin_scheme.initial_key(syllable) == Some(needle))
    })
}

impl MenuState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn open_items<'a>(&self, desc: &'a MenuDesc) -> &'a [MenuItem] {
        desc.items_at(&self.open_path).unwrap_or(&desc.items)
    }

    pub fn move_highlight(&mut self, desc: &MenuDesc, forward: bool) -> Option<usize> {
        let items = self.open_items(desc);
        if items.is_empty() {
            return None;
        }
        let count = items.len();
        let start = self
            .highlighted
            .unwrap_or(if forward { count - 1 } else { 0 });
        for step in 1..=count {
            let index = if forward {
                (start + step) % count
            } else {
                (start + count - step) % count
            };
            if items[index].selectable() {
                self.highlighted = Some(index);
                return Some(index);
            }
        }
        None
    }

    pub fn hover(&mut self, desc: &MenuDesc, point: unbound_math::Vec2) -> Option<usize> {
        let index = desc.item_at_offset(point, self.scroll_offset())?;
        let item = desc.items.get(index)?;
        if !item.selectable() {
            return self.highlighted;
        }
        if item.has_submenu() {
            self.open_path = vec![index];
            self.highlighted = None;
            return Some(index);
        } else if self.open_path.is_empty() {
            self.highlighted = Some(index);
        } else {
            self.open_path.clear();
            self.highlighted = Some(index);
        }
        self.highlighted
    }

    pub fn expand(&mut self, desc: &MenuDesc) -> bool {
        let Some(index) = self.highlighted else {
            return false;
        };
        let opens = self
            .open_items(desc)
            .get(index)
            .is_some_and(MenuItem::has_submenu);
        if opens {
            self.open_path.push(index);
            self.highlighted = None;
        }
        opens
    }

    pub fn collapse(&mut self) -> bool {
        let Some(parent) = self.open_path.pop() else {
            return false;
        };
        self.highlighted = Some(parent);
        true
    }

    pub fn typeahead(&mut self, desc: &MenuDesc, ch: char) -> Option<usize> {
        let items = self.open_items(desc);
        if items.is_empty() || ch.is_control() {
            return self.highlighted;
        }
        let needle = ch.to_lowercase().next()?;
        let pinyin_cfg = global_pinyin_config();
        let start = self.highlighted.map_or(0, |index| index + 1);
        for step in 0..items.len() {
            let index = (start + step) % items.len();
            let item = &items[index];
            if item.selectable()
                && item
                    .label
                    .chars()
                    .next()
                    .is_some_and(|first| matches_typeahead_initial(first, needle, pinyin_cfg))
            {
                self.highlighted = Some(index);
                return Some(index);
            }
        }
        self.highlighted
    }

    pub fn activate(&self, desc: &MenuDesc) -> Option<usize> {
        let index = self.highlighted?;
        self.open_items(desc)
            .get(index)
            .filter(|item| item.selectable())
            .map(|_| index)
    }

    pub fn ensure_scroll(&mut self, desc: &MenuDesc) -> bool {
        let list_vp = desc.list_viewport_rect();
        let overflow = desc.list_content_height() > list_vp.height() + f32::EPSILON;
        if overflow {
            self.scroll.get_or_insert_with(ScrollState::new);
        } else {
            self.scroll = None;
        }
        overflow
    }

    #[must_use]
    pub fn scroll_offset(&self) -> unbound_math::Vec2 {
        self.scroll
            .as_ref()
            .map_or(unbound_math::Vec2::ZERO, ScrollState::offset)
    }

    pub fn scroll_by(&mut self, desc: &MenuDesc, delta: unbound_math::Vec2) {
        self.ensure_scroll(desc);
        let list_vp = desc.list_viewport_rect();
        let view = ScrollViewDesc::new(
            list_vp,
            unbound_math::Vec2::new(list_vp.width(), desc.list_content_height()),
        );
        if let Some(scroll) = self.scroll.as_mut() {
            scroll.scroll_by(&view, delta);
            scroll.jump_to(&view, scroll.target());
        }
    }

    pub fn set_scrollbar_hovered(&mut self, hovered: bool) {
        self.scrollbar_hovered = hovered;
    }

    #[must_use]
    pub fn is_dragging_scrollbar(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    #[must_use]
    pub fn scrollbar_desc(&self, desc: &MenuDesc) -> ScrollBarDesc {
        let list_vp = desc.list_viewport_rect();
        let mut bar =
            ScrollBarDesc::vertical(list_vp, desc.list_content_height(), self.scroll_offset().y);
        bar.z = desc.z.saturating_add(2);
        bar.layer = HitLayer::TransientPopup;
        bar.hovered = self.scrollbar_hovered;
        bar.dragging = self.scrollbar_drag.is_some();
        bar
    }

    pub fn reduce_scrollbar_pointer(&mut self, desc: &MenuDesc, event: ScrollPointerEvent) -> bool {
        let list_vp = desc.list_viewport_rect();
        let overflow = desc.list_content_height() > list_vp.height() + f32::EPSILON;
        if !overflow {
            self.scrollbar_drag = None;
            return false;
        }
        self.ensure_scroll(desc);
        let view = ScrollViewDesc::new(
            list_vp,
            unbound_math::Vec2::new(list_vp.width(), desc.list_content_height()),
        );
        match event {
            ScrollPointerEvent::Press(pos) => {
                let bar = self.scrollbar_desc(desc);
                if bar.thumb_rect().contains_point(pos) {
                    self.scrollbar_drag = Some((pos.y, self.scroll_offset().y));
                    if let Some(scroll) = self.scroll.as_mut() {
                        scroll.reveal_scrollbar();
                    }
                    return true;
                }
                if let Some(next_y) = bar.jump_offset_for_track_click(pos) {
                    if let Some(scroll) = self.scroll.as_mut() {
                        scroll.jump_to(&view, unbound_math::Vec2::new(0.0, next_y));
                    }
                    return true;
                }
                false
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some((start_pointer, start_offset)) = self.scrollbar_drag else {
                    return false;
                };
                let bar = self.scrollbar_desc(desc);
                let next_y = bar.offset_for_drag(start_offset, start_pointer, pos.y);
                if let Some(scroll) = self.scroll.as_mut() {
                    scroll.jump_to(&view, unbound_math::Vec2::new(0.0, next_y));
                }
                true
            }
            ScrollPointerEvent::Release => self.scrollbar_drag.take().is_some(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MenuWidget {
    pub node: u64,
    pub anchor_node: u64,
    pub desc: MenuDesc,
    pub state: MenuState,
}

impl WidgetDesc for MenuWidget {
    fn rect(&self) -> Rect {
        self.desc.rect
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, _glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        emit_menu(self.node, self.anchor_node, &self.desc, &self.state, state).0
    }
}

#[must_use]
pub fn emit_menu(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
) -> (WidgetOutput, OverlayEntry) {
    emit_menu_with_rows(node, anchor_node, desc, state, control, &[])
}

#[must_use]
pub fn emit_menu_with_rows(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
    rows: &[MenuItemRenderRow<'_>],
) -> (WidgetOutput, OverlayEntry) {
    emit_menu_with_rows_and_quick_actions(node, anchor_node, desc, state, control, rows, &[])
}

#[must_use]
pub fn emit_menu_with_defaults(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
    defaults: Option<&WidgetStyleDefaults>,
) -> (WidgetOutput, OverlayEntry) {
    emit_menu_with_rows_and_quick_actions_with_defaults(
        node,
        anchor_node,
        desc,
        state,
        control,
        &[],
        &[],
        defaults,
    )
}

#[must_use]
pub fn emit_menu_with_rows_and_quick_actions(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
    rows: &[MenuItemRenderRow<'_>],
    quick_renders: &[MenuQuickActionRender<'_>],
) -> (WidgetOutput, OverlayEntry) {
    emit_menu_with_rows_and_quick_actions_with_defaults(
        node,
        anchor_node,
        desc,
        state,
        control,
        rows,
        quick_renders,
        None,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_menu_with_rows_and_quick_actions_with_defaults(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
    rows: &[MenuItemRenderRow<'_>],
    quick_renders: &[MenuQuickActionRender<'_>],
    defaults: Option<&WidgetStyleDefaults>,
) -> (WidgetOutput, OverlayEntry) {
    let rect = desc.rect;
    let offset = state.scroll_offset();
    let mut primitives: Vec<GpuPrimitiveInstance> = Vec::with_capacity(desc.items.len() * 3);
    let mut payloads = Vec::new();
    let mut out = WidgetOutput::default();

    let patch = desc.style_patch.merge(defaults.map_or(
        StylePatch::EMPTY,
        WidgetStyleDefaults::context_menu,
    ));
    let panel_radius = patch.radius.unwrap_or(desc.radius).max(0.0);
    let panel_pad = desc.effective_panel_padding();
    let hover_fill = patch.bg_hover.unwrap_or(Token::HOVER);
    let pressed_fill = patch.bg_pressed.unwrap_or(Token::PRESSED);
    let selected_fill = patch.bg_checked.unwrap_or(Token::NAV_SELECTED);
    let fg_primary = patch.fg.unwrap_or(Token::TEXT_PRIMARY);
    let fg_hover = patch.fg_hover.unwrap_or(fg_primary);
    let fg_disabled = patch.fg_disabled.unwrap_or(Token::TEXT_DISABLED);

    let effective_override = desc.surface_override.or({
        if desc.backdrop_blur <= 0.0 {
            Some(SurfaceOverride::Style(SurfaceStyle::Solid))
        } else {
            None
        }
    });
    let mut panel_chrome = SurfaceChrome::overlay(rect, desc.z)
        .with_node(node)
        .with_radius(panel_radius)
        .with_elevation(OverlayElevationTier::Menu)
        .with_opacity(if control.disabled {
            crate::WINUI_DISABLED_OPACITY
        } else {
            1.0
        })
        .with_override_opt(effective_override);
    if let Some(bg) = patch.bg {
        panel_chrome = panel_chrome.with_fill_token(bg);
    }
    if let Some(border) = patch.border {
        panel_chrome = panel_chrome.with_border_token(border);
    }
    if let Some(border_width) = patch.border_width {
        panel_chrome = panel_chrome.with_border_width(border_width);
    }
    out = out.with_surface(panel_chrome);

    let row_z = desc.z.saturating_add(1);
    let has_indicator_col = desc.has_indicator_column();
    let indicator_advance = if has_indicator_col {
        MENU_INDICATOR_ADVANCE
    } else {
        0.0
    };

    if let Some(bar_rect) = desc.quick_bar_rect() {
        let translated_bar = bar_rect.translate(unbound_math::Vec2::new(0.0, -offset.y));
        let qa_count = desc.quick_actions.len();
        for (qa_idx, action) in desc.quick_actions.iter().enumerate() {
            let Some(raw_cell) = desc.quick_action_rect(qa_idx) else {
                continue;
            };
            let cell = raw_cell.translate(unbound_math::Vec2::new(0.0, -offset.y));
            let qa_render = quick_renders.get(qa_idx);
            let qa_phase = qa_render.map_or(PointerPhase::Idle, |r| r.phase);
            let qa_disabled = control.disabled || !action.enabled;

            let pill = Rect::new(
                cell.origin.x + 2.0,
                cell.origin.y + 2.0,
                (cell.width() - 4.0).max(0.0),
                (cell.height() - 4.0).max(0.0),
            );
            let (pill_fill, pill_visible) = if qa_disabled {
                (Token::NONE, false)
            } else if qa_phase == PointerPhase::Pressed {
                (pressed_fill, true)
            } else if qa_phase == PointerPhase::Hovered {
                (hover_fill, true)
            } else {
                (Token::NONE, false)
            };
            let qa_radii = concentric_inner_radii(
                [rect.origin.x, rect.origin.y, rect.width(), rect.height()],
                [panel_radius; 4],
                [pill.origin.x, pill.origin.y, pill.width(), pill.height()],
                [MENU_ITEM_RADIUS; 4],
            );
            let mut qa_slot = surface_radii(pill, qa_radii, pill_fill, row_z);
            if !pill_visible {
                qa_slot.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, 0.0);
            }
            let qa_prim_idx = primitives.len();
            primitives.push(qa_slot);
            out.mark_concentric_primitive(qa_prim_idx, [MENU_ITEM_RADIUS; 4]);

            let qa_fg = if qa_disabled {
                fg_disabled
            } else if qa_phase == PointerPhase::Hovered || qa_phase == PointerPhase::Pressed {
                fg_hover
            } else {
                fg_primary
            };

            if action.icon != WidgetIcon::None {
                let icon_y = if action.label.is_empty() {
                    pill.origin.y + (pill.height() - MENU_QUICK_ACTION_ICON_SIZE) * 0.5
                } else {
                    pill.origin.y + 7.0
                };
                let icon_rect = Rect::new(
                    pill.origin.x + (pill.width() - MENU_QUICK_ACTION_ICON_SIZE) * 0.5,
                    icon_y,
                    MENU_QUICK_ACTION_ICON_SIZE,
                    MENU_QUICK_ACTION_ICON_SIZE,
                );
                let qa_key = menu_quick_action_node(node, qa_idx);
                push_widget_icon_command_with_motion(
                    &action.icon,
                    icon_rect,
                    MENU_QUICK_ACTION_ICON_SIZE,
                    qa_fg,
                    qa_disabled,
                    row_z,
                    Some(icon_motion_m1_dense(
                        qa_idx as u16,
                        Some(qa_key),
                        qa_disabled,
                        false,
                    )),
                    &mut out.icons,
                );
            }

            let qa_glyphs = qa_render.map_or(&[][..], |r| r.label_glyphs);
            if !qa_glyphs.is_empty() {
                glyphs(qa_glyphs, qa_fg, row_z, &mut primitives, &mut payloads);
            }

            if qa_idx + 1 < qa_count {
                let v_div = Rect::new(
                    cell.max().x - 0.5,
                    cell.origin.y + 8.0,
                    1.0,
                    (cell.height() - 16.0).max(0.0),
                );
                primitives.push(instance(
                    v_div,
                    [0.0; 4],
                    Token::DIVIDER,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Content,
                    row_z,
                ));
            }

            if !qa_disabled {
                let qa_key = menu_quick_action_node(node, qa_idx);
                let qa_hit = HitRegion::new(
                    qa_key,
                    HitLayer::TransientPopup,
                    u32::from(desc.z).saturating_add(1),
                    pill,
                )
                .with_cursor(CursorKind::Pointer);
                let qa_a11y = A11yNode::new(Role::MenuItem, action.label.clone(), pill)
                    .clickable()
                    .disabled(false);
                out.with_sub_control(qa_key, qa_hit, qa_a11y, true);
            }
        }

        if !desc.items.is_empty() {
            let inset_x = panel_pad + 8.0;
            let sep_y = translated_bar.max().y + MENU_SEPARATOR_HEIGHT * 0.5 - 0.5;
            let h_div = Rect::new(
                rect.origin.x + inset_x,
                sep_y,
                (rect.width() - inset_x * 2.0).max(0.0),
                1.0,
            );
            primitives.push(instance(
                h_div,
                [0.0; 4],
                Token::DIVIDER,
                Token::NONE,
                0.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Content,
                row_z,
            ));
        }
    }

    for (index, item) in desc.items.iter().enumerate() {
        let row = desc
            .item_rect(index)
            .translate(unbound_math::Vec2::new(0.0, -offset.y));
        if item.separator {
            let inset_x = panel_pad + 8.0;
            let line = Rect::new(
                row.origin.x + inset_x,
                row.center().y - 0.5,
                (row.width() - inset_x * 2.0).max(0.0),
                1.0,
            );
            primitives.push(instance(
                line,
                [0.0; 4],
                Token::DIVIDER,
                Token::NONE,
                0.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Content,
                row_z,
            ));
            let mut placeholder = surface(Rect::ZERO, 0.0, Token::NONE, row_z);
            placeholder.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, 0.0);
            primitives.push(placeholder);
            continue;
        }

        let render_row = rows.get(index);
        let row_phase = render_row.map_or(PointerPhase::Idle, |r| r.phase);
        let item_disabled = control.disabled || item.disabled;
        let selectable = !item_disabled && item.selectable();

        let active_row = if state.open_path.is_empty() {
            state.highlighted == Some(index)
        } else {
            state.open_path.first() == Some(&index)
        };
        let show_selection_indicator =
            item.selected && !item.is_switch && item.checked.is_none() && item.radio.is_none();
        let (pill_fill, pill_visible) = if !selectable {
            if show_selection_indicator {
                (selected_fill, true)
            } else {
                (Token::NONE, false)
            }
        } else if row_phase == PointerPhase::Pressed {
            (pressed_fill, true)
        } else if row_phase == PointerPhase::Hovered || active_row {
            if item.danger {
                (Token::ERROR_SOFT, true)
            } else {
                (hover_fill, true)
            }
        } else if show_selection_indicator {
            (selected_fill, true)
        } else {
            (Token::NONE, false)
        };

        let pill = Rect::new(
            row.origin.x + panel_pad,
            row.origin.y + 2.0,
            (row.size.x - panel_pad * 2.0).max(0.0),
            (row.size.y - 4.0).max(0.0),
        );
        let slot_radii = concentric_inner_radii(
            [rect.origin.x, rect.origin.y, rect.width(), rect.height()],
            [panel_radius; 4],
            [pill.origin.x, pill.origin.y, pill.width(), pill.height()],
            [MENU_ITEM_RADIUS; 4],
        );
        let mut slot = surface_radii(pill, slot_radii, pill_fill, row_z);
        if !pill_visible {
            slot.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, 0.0);
        }
        let slot_idx = primitives.len();
        primitives.push(slot);
        out.mark_concentric_primitive(slot_idx, [MENU_ITEM_RADIUS; 4]);

        let fg_color = if item.loading {
            Token::TEXT_SECONDARY
        } else if item_disabled {
            fg_disabled
        } else if item.danger {
            Token::ERROR
        } else if selectable && (row_phase == PointerPhase::Hovered || active_row) {
            fg_hover
        } else {
            fg_primary
        };
        let label_glyphs = render_row.map_or(&[][..], |r| r.label_glyphs);
        let shortcut_glyphs = render_row.map_or(&[][..], |r| r.shortcut_glyphs);

        if label_glyphs.is_empty() {
            primitives.push(instance(
                row,
                [0.0; 4],
                Token::NONE,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Content,
                row_z,
            ));
        } else {
            glyphs(
                label_glyphs,
                fg_color,
                row_z,
                &mut primitives,
                &mut payloads,
            );
        }

        if has_indicator_col && !item.is_switch {
            if item.radio == Some(true) {
                let dot_rect = Rect::new(
                    pill.origin.x + 10.0 + (MENU_INDICATOR_SLOT_WIDTH - MENU_RADIO_DOT_SIZE) * 0.5,
                    row.origin.y + (row.size.y - MENU_RADIO_DOT_SIZE) * 0.5,
                    MENU_RADIO_DOT_SIZE,
                    MENU_RADIO_DOT_SIZE,
                );
                primitives.push(instance(
                    dot_rect,
                    [MENU_RADIO_DOT_SIZE * 0.5; 4],
                    fg_color,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Content,
                    row_z,
                ));
            } else if item.checked == Some(true) {
                let check_rect = Rect::new(
                    pill.origin.x + 10.0 + (MENU_INDICATOR_SLOT_WIDTH - MENU_CHECK_ICON_SIZE) * 0.5,
                    row.origin.y + (row.size.y - MENU_CHECK_ICON_SIZE) * 0.5,
                    MENU_CHECK_ICON_SIZE,
                    MENU_CHECK_ICON_SIZE,
                );
                out.icons.push(IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::Check),
                    check_rect,
                    MENU_CHECK_ICON_SIZE,
                    IconRenderOptions::new(fg_color)
                        .with_disabled(item_disabled)
                        .with_z(row_z),
                ));
            }
        }

        if item.widget_icon != WidgetIcon::None {
            let icon_y = if item.slider.is_some() {
                row.origin.y + 4.0 + (20.0 - MENU_ICON_SIZE) * 0.5
            } else {
                row.origin.y + (row.size.y - MENU_ICON_SIZE) * 0.5
            };
            let icon_rect = Rect::new(
                pill.origin.x + 10.0 + indicator_advance,
                icon_y,
                MENU_ICON_SIZE,
                MENU_ICON_SIZE,
            );
            if item.loading {
                push_widget_icon_command_with_motion(
                    &item.widget_icon,
                    icon_rect,
                    MENU_ICON_SIZE,
                    fg_color,
                    false,
                    row_z,
                    Some(icon_motion_active_loop(
                        1000_u16.saturating_add(index as u16),
                        Some(menu_item_node(node, index)),
                        control.disabled,
                    )),
                    &mut out.icons,
                );
            } else {
                push_widget_icon_command(
                    &item.widget_icon,
                    icon_rect,
                    MENU_ICON_SIZE,
                    fg_color,
                    item_disabled,
                    row_z,
                    &mut out.icons,
                );
            }
        }

        if item.is_switch {
            let on = item.checked == Some(true);
            let track_rect = switch_track_rect(pill, row);
            let track_radius = MENU_SWITCH_PILL_HEIGHT * 0.5;
            let (track_fill, track_border, track_stroke) = if item_disabled {
                (Token::NONE, Token::CONTROL_STRONG_STROKE_DISABLED, 1.0)
            } else if on {
                let on_fill = if row_phase == PointerPhase::Pressed {
                    Token::PRIMARY_PRESSED
                } else if row_phase == PointerPhase::Hovered || active_row {
                    Token::PRIMARY_HOVER
                } else {
                    Token::PRIMARY
                };
                (on_fill, Token::NONE, 0.0)
            } else if row_phase == PointerPhase::Hovered
                || row_phase == PointerPhase::Pressed
                || active_row
            {
                (Token::HOVER, Token::CONTROL_TRACK_STROKE, 1.0)
            } else {
                (
                    Token::CONTROL_ALT_FILL_SECONDARY,
                    Token::CONTROL_TRACK_STROKE,
                    1.0,
                )
            };
            primitives.push(
                outlined(
                    track_rect,
                    track_radius,
                    track_fill,
                    track_border,
                    track_stroke,
                    0.0,
                    row_z,
                )
                .with_corner_exempt(),
            );

            let knob_inset = (MENU_SWITCH_PILL_HEIGHT - MENU_SWITCH_KNOB_SIZE) * 0.5;
            let knob_x = if on {
                track_rect.max().x - knob_inset - MENU_SWITCH_KNOB_SIZE
            } else {
                track_rect.origin.x + knob_inset
            };
            let knob_rect = Rect::new(
                knob_x,
                track_rect.origin.y + knob_inset,
                MENU_SWITCH_KNOB_SIZE,
                MENU_SWITCH_KNOB_SIZE,
            );
            let knob_fill = if item_disabled {
                Token::CONTROL_DISABLED_THUMB
            } else if on {
                Token::CONTROL_THUMB_ON
            } else {
                Token::SWITCH_THUMB_OFF
            };
            primitives.push(
                outlined(
                    knob_rect,
                    MENU_SWITCH_KNOB_SIZE * 0.5,
                    knob_fill,
                    Token::NONE,
                    0.0,
                    0.0,
                    row_z,
                )
                .with_corner_exempt(),
            );
        } else if item.has_submenu() {
            let chevron_rect = Rect::new(
                pill.max().x - 10.0 - MENU_SUBMENU_ARROW_SIZE,
                row.origin.y + (row.size.y - MENU_SUBMENU_ARROW_SIZE) * 0.5,
                MENU_SUBMENU_ARROW_SIZE,
                MENU_SUBMENU_ARROW_SIZE,
            );
            let arrow_color = if item_disabled {
                Token::TEXT_DISABLED
            } else {
                Token::SUBMENU_ARROW
            };
            out.icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::ChevronRight),
                    chevron_rect,
                    MENU_SUBMENU_ARROW_SIZE,
                    IconRenderOptions::new(arrow_color)
                        .with_disabled(item_disabled)
                        .with_z(row_z),
                )
                .with_motion_slot(icon_motion_m1_dense(
                    2000_u16.saturating_add(index as u16),
                    Some(menu_item_node(node, index)),
                    item_disabled,
                    false,
                )),
            );
        } else if !shortcut_glyphs.is_empty() {
            let shortcut_color = if item_disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            glyphs(
                shortcut_glyphs,
                shortcut_color,
                row_z,
                &mut primitives,
                &mut payloads,
            );
        }

        if let Some(spec) = item.slider.as_ref() {
            let track = desc.slider_track_rect_in_row(row);
            let track_radius = MENU_SLIDER_TRACK_HEIGHT * 0.5;
            let ratio = spec.ratio();
            let fill_rect = Rect::new(
                track.origin.x,
                track.origin.y,
                track.size.x * ratio,
                track.size.y,
            );
            let half_thumb = MENU_SLIDER_THUMB_SIZE * 0.5;
            let thumb_rect = Rect::new(
                track.origin.x + track.size.x * ratio - half_thumb,
                track.origin.y + track.size.y * 0.5 - half_thumb,
                MENU_SLIDER_THUMB_SIZE,
                MENU_SLIDER_THUMB_SIZE,
            );
            let dot_rect = Rect::new(
                thumb_rect.origin.x + (MENU_SLIDER_THUMB_SIZE - MENU_SLIDER_THUMB_DOT) * 0.5,
                thumb_rect.origin.y + (MENU_SLIDER_THUMB_SIZE - MENU_SLIDER_THUMB_DOT) * 0.5,
                MENU_SLIDER_THUMB_DOT,
                MENU_SLIDER_THUMB_DOT,
            );
            let track_token = if item_disabled {
                Token::SLIDER_TRACK_DISABLED
            } else {
                Token::CONTROL_TRACK
            };
            let fill_token = if item_disabled {
                Token::SLIDER_FILL_DISABLED
            } else if row_phase == PointerPhase::Pressed {
                Token::PRIMARY_PRESSED
            } else if row_phase == PointerPhase::Hovered || active_row {
                Token::PRIMARY_HOVER
            } else {
                Token::PRIMARY
            };
            let thumb_fill = if item_disabled {
                Token::SLIDER_THUMB_DISABLED
            } else {
                Token::PRIMARY
            };
            let thumb_border = if item_disabled {
                Token::CONTROL_DISABLED_BORDER
            } else {
                Token::OUTLINE
            };
            primitives.push(surface(track, track_radius, track_token, row_z));
            primitives.push(surface(fill_rect, track_radius, fill_token, row_z));
            primitives.push(outlined(
                thumb_rect,
                half_thumb,
                Token::SLIDER_THUMB_DISK,
                thumb_border,
                1.0,
                0.0,
                row_z,
            ));
            primitives.push(surface(
                dot_rect,
                MENU_SLIDER_THUMB_DOT * 0.5,
                thumb_fill,
                row_z,
            ));
        }

        push_selection_indicator(
            &mut primitives,
            pill,
            SelectionIndicatorState::new(
                show_selection_indicator,
                row_phase == PointerPhase::Pressed && !item_disabled,
                item_disabled,
                false,
            ),
            row_z,
        );

        if selectable {
            let item_key = menu_item_node(node, index);
            let item_hit = HitRegion::new(
                item_key,
                HitLayer::TransientPopup,
                u32::from(desc.z).saturating_add(1),
                pill,
            )
            .with_cursor(CursorKind::Pointer);
            let item_role = if item.slider.is_some() {
                Role::Slider
            } else if item.checked.is_some() {
                Role::MenuItemCheckBox
            } else if item.radio.is_some() {
                Role::MenuItemRadio
            } else {
                Role::MenuItem
            };
            let item_label = if item.label.is_empty() {
                "Menu item".to_owned()
            } else {
                item.label.clone()
            };
            let mut item_a11y = A11yNode::new(item_role, item_label, pill)
                .clickable()
                .disabled(false)
                .selected(item.selected || item.radio == Some(true));
            if let Some(checked) = item.checked {
                item_a11y = item_a11y.with_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                });
            }
            if let Some(spec) = item.slider.as_ref() {
                item_a11y = item_a11y
                    .with_value(
                        spec.value_label
                            .clone()
                            .unwrap_or_else(|| format!("{}", spec.value)),
                    )
                    .with_numeric_value(f64::from(spec.value))
                    .with_numeric_range(
                        f64::from(spec.min),
                        f64::from(spec.max),
                        (spec.step > 0.0).then_some(f64::from(spec.step)),
                    );
                item_a11y.actions.insert(A11yAction::Increment);
                item_a11y.actions.insert(A11yAction::Decrement);
                item_a11y.actions.insert(A11yAction::SetValue);
            }
            if item.submenu.is_some() || item.lazy_submenu {
                let is_open = state.open_path.first().copied() == Some(index);
                item_a11y = item_a11y.expanded(is_open);
                item_a11y.actions.insert(A11yAction::Expand);
                item_a11y.actions.insert(A11yAction::Collapse);
            }
            out.with_sub_control(item_key, item_hit, item_a11y, true);
        }
    }

    let list_viewport = desc.list_viewport_rect();
    let overflow = desc.list_content_height() > list_viewport.height() + f32::EPSILON;
    if overflow {
        let list_clip_idx = out.push_clip(GpuClipNode::from_aabb(list_viewport.to_min_max_array()));
        for prim in &mut primitives {
            if prim.clip_idx == CLIP_NONE {
                prim.clip_idx = list_clip_idx;
            }
        }
        for cmd in &mut out.icons {
            if cmd.clip_idx == CLIP_NONE {
                cmd.clip_idx = list_clip_idx;
            }
        }
        out.sub_hits.retain_mut(|hit| {
            let clipped = hit.bounds.intersect(&list_viewport);
            if !clipped.is_empty() {
                hit.bounds = clipped;
                true
            } else {
                false
            }
        });
        let mut bar = state.scrollbar_desc(desc);
        bar.hovered = bar.hovered
            || (!control.disabled
                && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
        bar.disabled = control.disabled;
        let bar_out = emit_scrollbar(node, &bar);
        primitives.extend(bar_out.output.primitives);
        if !control.disabled {
            for hit in bar_out.hits {
                out.sub_hits.push(hit);
            }
        }
        out.scroll_areas
            .push(crate::scroll::ScrollableArea::from_scrollbar_desc(
                node,
                &bar,
                crate::scroll::ScrollPersistence::Ephemeral,
            ));
    }

    out.primitives = primitives;
    out.payloads = payloads;
    out.hit = Some(HitRegion::new(node, HitLayer::TransientPopup, u32::from(desc.z), rect));
    let selectable_count = desc
        .items
        .iter()
        .filter(|it| !it.separator && !it.loading)
        .count();
    let mut menu_a11y = A11yNode::new(Role::Menu, "Menu", rect)
        .disabled(control.disabled)
        .with_size_of_set(selectable_count);
    if let Some(hl) = state.highlighted.filter(|&i| i < desc.items.len()) {
        menu_a11y = menu_a11y.with_active_descendant(menu_item_node(node, hl));
    }
    out.a11y = Some(menu_a11y);
    out.focusable = false;

    (out, OverlayEntry::menu(node, anchor_node, rect))
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_menu_with_text_ctx(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
    row_phases: &[PointerPhase],
    label_font_size: f32,
    text_ctx: &mut TextCtx<'_>,
) -> (WidgetOutput, OverlayEntry) {
    emit_menu_with_quick_actions_text_ctx(
        node,
        anchor_node,
        desc,
        state,
        control,
        row_phases,
        &[],
        label_font_size,
        text_ctx,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_menu_with_quick_actions_text_ctx(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
    row_phases: &[PointerPhase],
    quick_action_phases: &[PointerPhase],
    label_font_size: f32,
    text_ctx: &mut TextCtx<'_>,
) -> (WidgetOutput, OverlayEntry) {
    emit_menu_with_quick_actions_and_footer_text_ctx(
        node,
        anchor_node,
        desc,
        state,
        control,
        row_phases,
        quick_action_phases,
        label_font_size,
        text_ctx,
        None,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_menu_with_quick_actions_and_footer_text_ctx(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
    row_phases: &[PointerPhase],
    quick_action_phases: &[PointerPhase],
    label_font_size: f32,
    text_ctx: &mut TextCtx<'_>,
    footer_popover: Option<&mut NestedHoverPopoverState>,
) -> (WidgetOutput, OverlayEntry) {
    emit_menu_with_quick_actions_and_footer_text_ctx_with_defaults(
        node,
        anchor_node,
        desc,
        state,
        control,
        row_phases,
        quick_action_phases,
        label_font_size,
        text_ctx,
        footer_popover,
        None,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_menu_with_quick_actions_and_footer_text_ctx_with_defaults(
    node: u64,
    anchor_node: u64,
    desc: &MenuDesc,
    state: &MenuState,
    control: ControlState,
    row_phases: &[PointerPhase],
    quick_action_phases: &[PointerPhase],
    label_font_size: f32,
    text_ctx: &mut TextCtx<'_>,
    footer_popover: Option<&mut NestedHoverPopoverState>,
    defaults: Option<&WidgetStyleDefaults>,
) -> (WidgetOutput, OverlayEntry) {
    let label_inset_x = desc.label_inset_x();
    let panel_pad = desc.effective_panel_padding();
    let offset = state.scroll_offset();
    let row_z = desc.z.saturating_add(1);
    let dialect = KeyDisplayDialect::host_default();

    let aligned_shortcut_col_w = measure_shortcut_column_width(
        desc.items.iter().filter_map(|item| {
            if item.separator || item.slider.is_some() || item.is_switch || item.has_submenu() {
                None
            } else {
                item.effective_shortcut_spec()
            }
        }),
        dialect,
        KbdSize::Xs,
        KbdVariant::Plain,
        Some(text_ctx),
    );
    let aligned_shortcut_col = (aligned_shortcut_col_w > 0.0).then_some(aligned_shortcut_col_w);

    let mut shaped_labels: Vec<Vec<GlyphQuad>> = Vec::with_capacity(desc.items.len());
    let mut shaped_trailing: Vec<Vec<GlyphQuad>> = Vec::with_capacity(desc.items.len());
    let mut row_hints: Vec<Option<ShortcutHintDesc>> = Vec::with_capacity(desc.items.len());

    for (idx, item) in desc.items.iter().enumerate() {
        if item.separator {
            shaped_labels.push(Vec::new());
            shaped_trailing.push(Vec::new());
            row_hints.push(None);
            continue;
        }

        let row_rect = desc
            .item_rect(idx)
            .translate(unbound_math::Vec2::new(0.0, -offset.y));
        let pill_left = row_rect.origin.x + panel_pad;
        let pill_right = row_rect.max().x - panel_pad;
        let label_left = pill_left + label_inset_x;
        let content_right = row_content_right(pill_right, label_left, item);

        if let Some(slider_spec) = item.slider.as_ref() {
            let item_disabled = control.disabled || item.disabled;
            let header_y = row_rect.origin.y + 4.0;
            let header_h = 20.0;
            let total_w = (content_right - label_left).max(0.0);
            let trailing_text = slider_spec.display_trailing_text(item_disabled);
            let trailing_font_size = (label_font_size - 2.0).max(11.0);
            let (trailing_w, trailing_glyphs) = if !trailing_text.is_empty() && total_w > 0.0 {
                let raw_w = text_ctx
                    .measure_line(&trailing_text, trailing_font_size, 400)
                    .x
                    .min(total_w);
                let fitted_trailing =
                    text_ctx.ellipsize_line(&trailing_text, trailing_font_size, 400, total_w);
                let glyphs_vec = if fitted_trailing.is_empty() {
                    Vec::new()
                } else {
                    text_ctx.shape_line(
                        &fitted_trailing,
                        Rect::new(label_left, header_y, total_w, header_h),
                        trailing_font_size,
                        400,
                        AlignX::Right,
                        AlignY::Middle,
                    )
                };
                (raw_w, glyphs_vec)
            } else {
                (0.0, Vec::new())
            };
            let gap = if trailing_w > 0.0 { 8.0 } else { 0.0 };
            let label_max_w = (total_w - trailing_w - gap).max(0.0);
            let label_glyphs = if label_max_w > 0.0 && !item.label.is_empty() {
                let fitted =
                    text_ctx.ellipsize_line(&item.label, label_font_size, 400, label_max_w);
                if fitted.is_empty() {
                    Vec::new()
                } else {
                    text_ctx.shape_line(
                        &fitted,
                        Rect::new(label_left, header_y, label_max_w, header_h),
                        label_font_size,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    )
                }
            } else {
                Vec::new()
            };
            shaped_labels.push(label_glyphs);
            shaped_trailing.push(trailing_glyphs);
            row_hints.push(None);
            continue;
        }

        let spec = if item.is_switch || item.has_submenu() {
            None
        } else {
            item.effective_shortcut_spec()
        };
        let full_label_w = text_ctx.measure_line(&item.label, label_font_size, 400).x;
        let arb = arbitrate_row_shortcut_aligned(
            label_left,
            content_right,
            row_rect.origin.y,
            row_rect.size.y,
            full_label_w,
            spec.as_ref(),
            dialect,
            KbdSize::Xs,
            KbdVariant::Plain,
            row_z,
            aligned_shortcut_col,
            Some(text_ctx),
        );

        let label_glyphs = if arb.label_max_width > 0.0 && !item.label.is_empty() {
            let fitted =
                text_ctx.ellipsize_line(&item.label, label_font_size, 400, arb.label_max_width);
            if fitted.is_empty() {
                Vec::new()
            } else {
                let label_rect = Rect::new(
                    label_left,
                    row_rect.origin.y,
                    arb.label_max_width,
                    row_rect.size.y,
                );
                text_ctx.shape_line(
                    &fitted,
                    label_rect,
                    label_font_size,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                )
            }
        } else {
            Vec::new()
        };

        shaped_labels.push(label_glyphs);
        shaped_trailing.push(Vec::new());
        row_hints.push(arb.shortcut_hint);
    }

    let render_rows: Vec<MenuItemRenderRow<'_>> = shaped_labels
        .iter()
        .enumerate()
        .map(|(idx, label)| MenuItemRenderRow {
            label_glyphs: label.as_slice(),
            shortcut_glyphs: shaped_trailing[idx].as_slice(),
            phase: row_phases.get(idx).copied().unwrap_or(PointerPhase::Idle),
        })
        .collect();

    let mut shaped_quick_labels: Vec<Vec<GlyphQuad>> = Vec::with_capacity(desc.quick_actions.len());
    for (qa_idx, action) in desc.quick_actions.iter().enumerate() {
        let Some(raw_cell) = desc.quick_action_rect(qa_idx) else {
            shaped_quick_labels.push(Vec::new());
            continue;
        };
        if action.label.is_empty() {
            shaped_quick_labels.push(Vec::new());
            continue;
        }
        let cell = raw_cell.translate(unbound_math::Vec2::new(0.0, -offset.y));
        let pill_x = cell.origin.x + 2.0;
        let pill_y = cell.origin.y + 2.0;
        let pill_w = (cell.width() - 4.0).max(0.0);
        let max_w = (pill_w - 4.0).max(0.0);
        let fitted =
            text_ctx.ellipsize_line(&action.label, MENU_QUICK_ACTION_LABEL_SIZE, 400, max_w);
        if fitted.is_empty() {
            shaped_quick_labels.push(Vec::new());
            continue;
        }
        let label_rect = Rect::new(pill_x + 2.0, pill_y + 28.0, max_w, 18.0);
        shaped_quick_labels.push(text_ctx.shape_line(
            &fitted,
            label_rect,
            MENU_QUICK_ACTION_LABEL_SIZE,
            400,
            AlignX::Center,
            AlignY::Middle,
        ));
    }

    let quick_renders: Vec<MenuQuickActionRender<'_>> = shaped_quick_labels
        .iter()
        .enumerate()
        .map(|(idx, label)| MenuQuickActionRender {
            label_glyphs: label.as_slice(),
            phase: quick_action_phases
                .get(idx)
                .copied()
                .unwrap_or(PointerPhase::Idle),
        })
        .collect();

    let (mut out, entry) = emit_menu_with_rows_and_quick_actions_with_defaults(
        node,
        anchor_node,
        desc,
        state,
        control,
        &render_rows,
        &quick_renders,
        defaults,
    );
    let list_clip_idx = if !out.clips.is_empty() {
        Some(0u32)
    } else {
        None
    };
    for (idx, hint_opt) in row_hints.into_iter().enumerate() {
        let Some(hint_desc) = hint_opt else {
            continue;
        };
        let item_disabled = control.disabled || desc.items[idx].disabled;
        let mut hint_out = emit_shortcut_hint(
            menu_item_node(node, idx),
            &hint_desc,
            ControlState {
                disabled: item_disabled,
                ..ControlState::default()
            },
            Some(text_ctx),
        );
        if let Some(clip_idx) = list_clip_idx {
            for prim in &mut hint_out.primitives {
                if prim.clip_idx == CLIP_NONE {
                    prim.clip_idx = clip_idx;
                }
            }
            for cmd in &mut hint_out.icons {
                if cmd.clip_idx == CLIP_NONE {
                    cmd.clip_idx = clip_idx;
                }
            }
        }
        out.append_child_primitives(hint_out);
    }

    if let Some(footer) = desc.footer.as_ref().filter(|f| f.is_active()) {
        if let Some(divider_rect) = desc.footer_divider_rect() {
            out.primitives
                .push(surface(divider_rect, 0.0, Token::DIVIDER, row_z));
        }

        if let Some(kb_rect) = desc.footer_keyboard_rect() {
            let viewport = desc.viewport.unwrap_or(desc.rect);
            let popover_desc = footer.to_shortcut_popover_desc(kb_rect, viewport);
            let trigger_key = menu_footer_keyboard_node(node);
            let popover_key = menu_footer_shortcut_popover_key(node);
            if let Some(popover_state) = footer_popover {
                emit_shortcut_hint_popover_into_output_with_text_ctx(
                    trigger_key,
                    popover_key,
                    &popover_desc,
                    popover_state,
                    HitLayer::TransientPopup,
                    row_z,
                    &mut out,
                    Some(text_ctx),
                );
            } else {
                let mut idle_state = NestedHoverPopoverState::new();
                emit_shortcut_hint_popover_into_output_with_text_ctx(
                    trigger_key,
                    popover_key,
                    &popover_desc,
                    &mut idle_state,
                    HitLayer::TransientPopup,
                    row_z,
                    &mut out,
                    Some(text_ctx),
                );
            }
        } else {
            if let Some(popover_state) = footer_popover {
                popover_state.close();
            }
            if let (Some(footer_rect), Some(caption)) = (
                desc.footer_rect(),
                footer
                    .caption
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) {
                let caption_w = (footer_rect.width() - 24.0).max(0.0);
                if caption_w > 0.0 {
                    let caption_rect = Rect::new(
                        footer_rect.origin.x + 12.0,
                        footer_rect.origin.y,
                        caption_w,
                        footer_rect.height(),
                    );
                    let cap_glyphs = text_ctx.shape_line_ellipsized(
                        caption,
                        caption_rect,
                        MENU_FOOTER_CAPTION_FONT_SIZE,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    );
                    if !cap_glyphs.is_empty() {
                        let fg = if control.disabled {
                            Token::TEXT_DISABLED
                        } else {
                            Token::TEXT_SECONDARY
                        };
                        glyphs(
                            &cap_glyphs,
                            fg,
                            row_z,
                            &mut out.primitives,
                            &mut out.payloads,
                        );
                    }
                }
            }
        }
    } else if let Some(popover_state) = footer_popover {
        popover_state.close();
    }

    (out, entry)
}

#[must_use]
pub fn separator_indices(desc: &MenuDesc) -> Vec<usize> {
    desc.items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| item.separator.then_some(index))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> MenuDesc {
        MenuDesc::new(
            Rect::new(100.0, 100.0, 220.0, 150.0),
            vec![
                MenuItem::action("Open").with_shortcut("Ctrl+O"),
                MenuItem::separator(),
                MenuItem::action("Disabled").disabled(),
                MenuItem::action("Quit"),
            ],
        )
    }

    fn dummy_quad(x: f32, y: f32) -> GlyphQuad {
        GlyphQuad {
            rect: Rect::new(x, y, 8.0, 12.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }
    }

    #[test]
    fn arrow_navigation_skips_separators_and_disabled_rows() {
        let desc = desc();
        let mut state = MenuState::new();
        assert_eq!(state.move_highlight(&desc, true), Some(0));
        assert_eq!(state.move_highlight(&desc, true), Some(3));
        assert_eq!(state.move_highlight(&desc, true), Some(0));
        assert_eq!(state.move_highlight(&desc, false), Some(3));
    }

    #[test]
    fn enter_returns_the_highlighted_action_only() {
        let desc = desc();
        let mut state = MenuState::new();
        assert_eq!(state.activate(&desc), None);
        state.highlighted = Some(2);
        assert_eq!(
            state.activate(&desc),
            None,
            "a disabled row cannot activate"
        );
        state.highlighted = Some(3);
        assert_eq!(state.activate(&desc), Some(3));
    }

    #[test]
    fn hovering_a_disabled_row_does_not_highlight_it() {
        let desc = desc();
        let mut state = MenuState::new();
        assert_eq!(
            state.hover(&desc, unbound_math::Vec2::new(120.0, 175.0)),
            None
        );
        assert_eq!(
            state.hover(&desc, unbound_math::Vec2::new(120.0, 115.0)),
            Some(0)
        );
    }

    #[test]
    fn the_primitive_count_is_constant_for_a_fixed_menu() {
        let desc = desc();
        let state = MenuState::new();
        let control = ControlState::default();
        let a = emit_menu(1, 2, &desc, &state, control).0.primitives.len();
        let mut highlighted = MenuState::new();
        highlighted.highlighted = Some(0);
        let b = emit_menu(1, 2, &desc, &highlighted, control)
            .0
            .primitives
            .len();
        assert_eq!(a, b);
    }

    #[test]
    fn a_menu_exposes_menu_item_semantics() {
        let desc = desc();
        let item = desc.item_a11y(0).unwrap();
        assert_eq!(item.role, Role::MenuItem);
        assert_eq!(item.label, "Open");
        assert!(desc.item_a11y(1).unwrap().label.is_empty());
        assert_eq!(separator_indices(&desc), vec![1]);
    }

    #[test]
    fn menu_item_widget_icon_emits_external_texture_and_preserves_constant_count() {
        let desc = MenuDesc::new(
            Rect::new(100.0, 100.0, 220.0, 120.0),
            vec![
                MenuItem::action("Open").with_widget_icon(WidgetIcon::external_texture(61)),
                MenuItem::action("Disabled")
                    .disabled()
                    .with_widget_icon(WidgetIcon::external_texture(62)),
            ],
        );
        let idle = MenuState::new();
        let mut hovered = MenuState::new();
        hovered.highlighted = Some(0);

        let idle_out = emit_menu(1, 2, &desc, &idle, ControlState::default()).0;
        let hovered_out = emit_menu(1, 2, &desc, &hovered, ControlState::default()).0;
        assert_eq!(idle_out.primitives.len(), hovered_out.primitives.len());
        assert_eq!(idle_out.icons.len(), hovered_out.icons.len());

        let img_enabled = idle_out
            .icons
            .iter()
            .find(|c| c.source == IconSource::external_texture(61))
            .expect("enabled menu item external icon");
        assert_eq!(img_enabled.options.size, Some(MENU_ICON_SIZE));
        assert!(!img_enabled.options.disabled);

        let img_disabled = idle_out
            .icons
            .iter()
            .find(|c| c.source == IconSource::external_texture(62))
            .expect("disabled menu item external icon");
        assert_eq!(img_disabled.options.size, Some(MENU_ICON_SIZE));
        assert!(img_disabled.options.disabled);
    }

    #[test]
    fn context_menu_desc_uses_win11_geometry_padding_and_separator_height() {
        let items = vec![
            MenuItem::action("Open").with_shortcut("Ctrl+O"),
            MenuItem::separator(),
            MenuItem::action("Delete").danger(true),
        ];
        let desc = MenuDesc::context_menu(Rect::new(20.0, 30.0, 220.0, 0.0), items);
        assert_eq!(desc.item_height, CONTEXT_MENU_ITEM_HEIGHT);
        assert_eq!(desc.radius, MENU_RADIUS);
        let expected_h =
            MENU_PANEL_PADDING * 2.0 + CONTEXT_MENU_ITEM_HEIGHT * 2.0 + MENU_SEPARATOR_HEIGHT;
        assert_eq!(desc.content_height(), expected_h);

        let r0 = desc.item_rect(0);
        let r1 = desc.item_rect(1);
        let r2 = desc.item_rect(2);
        assert_eq!(r0.origin.y, 30.0 + MENU_PANEL_PADDING);
        assert_eq!(r0.height(), CONTEXT_MENU_ITEM_HEIGHT);
        assert_eq!(r1.origin.y, r0.max().y);
        assert_eq!(r1.height(), MENU_SEPARATOR_HEIGHT);
        assert_eq!(r2.origin.y, r1.max().y);
        assert_eq!(r2.height(), CONTEXT_MENU_ITEM_HEIGHT);

        let sized =
            MenuDesc::context_menu(Rect::new(20.0, 30.0, 220.0, expected_h), desc.items.clone());
        assert_eq!(
            sized.item_at(unbound_math::Vec2::new(40.0, r0.center().y)),
            Some(0)
        );
        assert_eq!(
            sized.item_at(unbound_math::Vec2::new(40.0, r1.center().y)),
            Some(1)
        );
        assert_eq!(
            sized.item_at(unbound_math::Vec2::new(40.0, r2.center().y)),
            Some(2)
        );
        assert_eq!(sized.item_at(unbound_math::Vec2::new(40.0, 31.0)), None);

        let custom = sized.with_item_height(36.0);
        assert_eq!(custom.item_height, 36.0);
        assert_eq!(
            custom.content_height(),
            MENU_PANEL_PADDING * 2.0 + 36.0 * 2.0 + MENU_SEPARATOR_HEIGHT
        );
    }

    #[test]
    fn emit_menu_with_rows_renders_win11_elements_sub_hits_and_constant_count() {
        let items = vec![
            MenuItem::action("Open")
                .with_widget_icon(WidgetIcon::external_texture(71))
                .with_shortcut("Ctrl+O"),
            MenuItem::separator(),
            MenuItem::action("Disabled")
                .disabled()
                .with_shortcut("Ctrl+D"),
            MenuItem::action("More").with_submenu(vec![MenuItem::action("Sub")]),
            MenuItem::action("Delete").danger(true),
        ];
        let mut desc = MenuDesc::context_menu(Rect::new(40.0, 50.0, 240.0, 0.0), items);
        desc.rect = Rect::new(40.0, 50.0, 240.0, desc.content_height());

        let q_open = [dummy_quad(80.0, 62.0)];
        let q_open_sc = [dummy_quad(220.0, 62.0)];
        let q_dis = [dummy_quad(80.0, 103.0)];
        let q_dis_sc = [dummy_quad(220.0, 103.0)];
        let q_more = [dummy_quad(80.0, 135.0)];
        let q_del = [dummy_quad(80.0, 167.0)];

        let make_rows = |p0: PointerPhase, p4: PointerPhase| {
            vec![
                MenuItemRenderRow {
                    label_glyphs: &q_open,
                    shortcut_glyphs: &q_open_sc,
                    phase: p0,
                },
                MenuItemRenderRow::default(),
                MenuItemRenderRow {
                    label_glyphs: &q_dis,
                    shortcut_glyphs: &q_dis_sc,
                    phase: PointerPhase::Hovered,
                },
                MenuItemRenderRow {
                    label_glyphs: &q_more,
                    shortcut_glyphs: &[],
                    phase: PointerPhase::Idle,
                },
                MenuItemRenderRow {
                    label_glyphs: &q_del,
                    shortcut_glyphs: &[],
                    phase: p4,
                },
            ]
        };

        let menu_key = 9001u64;
        let state = MenuState::new();
        let idle_rows = make_rows(PointerPhase::Idle, PointerPhase::Idle);
        let hover_rows = make_rows(PointerPhase::Hovered, PointerPhase::Hovered);
        let press_rows = make_rows(PointerPhase::Pressed, PointerPhase::Pressed);

        let idle_out = emit_menu_with_rows(
            menu_key,
            1,
            &desc,
            &state,
            ControlState::default(),
            &idle_rows,
        )
        .0;
        let hover_out = emit_menu_with_rows(
            menu_key,
            1,
            &desc,
            &state,
            ControlState::default(),
            &hover_rows,
        )
        .0;
        let press_out = emit_menu_with_rows(
            menu_key,
            1,
            &desc,
            &state,
            ControlState::default(),
            &press_rows,
        )
        .0;

        assert_eq!(idle_out.primitives.len(), hover_out.primitives.len());
        assert_eq!(idle_out.primitives.len(), press_out.primitives.len());

        let sub_nodes: Vec<u64> = idle_out.sub_hits.iter().map(|h| h.node).collect();
        assert_eq!(
            sub_nodes,
            vec![
                menu_item_node(menu_key, 0),
                menu_item_node(menu_key, 3),
                menu_item_node(menu_key, 4),
            ]
        );
        assert!(idle_out.sub_hits.iter().all(|h| h.layer == HitLayer::TransientPopup));

        assert!(
            hover_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::HOVER.raw())
                    && p.opacity() > 0.9)
        );
        assert!(
            hover_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::ERROR_SOFT.raw())
                    && p.opacity() > 0.9)
        );
        assert!(
            press_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::PRESSED.raw())
                    && p.opacity() > 0.9)
        );

        assert!(idle_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::Glyph && p.fill_token_or_uv == u32::from(Token::ERROR.raw())
        }));
        assert!(idle_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::Glyph
                && p.fill_token_or_uv == u32::from(Token::TEXT_DISABLED.raw())
        }));
        assert!(idle_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::Glyph
                && p.fill_token_or_uv == u32::from(Token::TEXT_SECONDARY.raw())
        }));
        assert!(idle_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
        }));
        let ext_img = idle_out
            .icons
            .iter()
            .find(|c| c.source == IconSource::external_texture(71))
            .expect("external icon draw command");
        assert_eq!(ext_img.options.size, Some(MENU_ICON_SIZE));
        assert!(!ext_img.options.disabled);
    }

    #[test]
    fn context_menu_emits_acrylic_backdrop_and_strict_layer_ordering() {
        let items = vec![
            MenuItem::action("Refresh").with_widget_icon(WidgetIcon::fluent(FluentIcon::Refresh)),
            MenuItem::action("Settings")
                .disabled()
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Settings)),
        ];
        let mut desc = MenuDesc::context_menu(Rect::new(40.0, 60.0, 220.0, 0.0), items);
        desc.rect = Rect::new(40.0, 60.0, 220.0, desc.content_height());
        desc.z = 1100;

        let req = desc
            .backdrop_request(42)
            .expect("context menu must emit an acrylic backdrop request");
        assert_eq!(req.blur, MENU_BACKDROP_BLUR);
        assert_eq!(req.corner_radii, [MENU_RADIUS; 4]);
        assert_eq!(req.z, 1100);

        let (out, _) = emit_menu(42, 1, &desc, &MenuState::new(), ControlState::default());
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.surfaces[0].z, 1100);

        let mut collector = crate::SceneCollector::new(0);
        collector.push(42, out.clone());
        assert_eq!(collector.backdrops.len(), 1);
        assert_eq!(collector.backdrops[0].z, 1100);
        let panel_bg = collector.primitives[0];
        assert_eq!(panel_bg.depth_u16(), 1100);
        assert!(panel_bg.opacity() < 0.5);

        let row_pill = out.primitives[0];
        assert_eq!(row_pill.depth_u16(), 1101);
        assert_eq!(
            (row_pill.prim_type_and_flags >> 16) & 0x7,
            u32::from(SubElement::Background as u8)
        );

        assert_eq!(out.icons.len(), 2);
        for cmd in &out.icons {
            assert!(cmd.options.z >= row_pill.depth_u16());
        }
        let disabled_icon = out
            .icons
            .iter()
            .find(|c| c.source == IconSource::fluent(FluentIcon::Settings))
            .expect("disabled menu icon command");
        assert!(disabled_icon.options.disabled);
        assert_eq!(disabled_icon.options.color, Token::TEXT_DISABLED);
    }

    #[test]
    fn menu_overlay_scrollbar_emits_only_when_overflowing_and_supports_drag_and_paging() {
        use crate::scroll::{
            SCROLLBAR_THUMB_IDLE_WIDTH, SCROLLBAR_THUMB_WIDTH, ScrollbarAxis, scrollbar_thumb_node,
            scrollbar_track_node,
        };
        use unbound_math::Vec2;

        let node = 88u64;
        let thumb_node = scrollbar_thumb_node(node, ScrollbarAxis::Vertical);
        let track_node = scrollbar_track_node(node, ScrollbarAxis::Vertical);

        let short_desc = desc();
        let short_state = MenuState::new();
        let short_out = emit_menu(node, 1, &short_desc, &short_state, ControlState::default()).0;
        assert!(
            !short_out
                .sub_hits
                .iter()
                .any(|h| h.node == thumb_node || h.node == track_node)
        );

        let items: Vec<MenuItem> = (0..20)
            .map(|i| MenuItem::action(format!("Item {i}")))
            .collect();
        let tall_desc = MenuDesc::new(Rect::new(40.0, 40.0, 220.0, 200.0), items);
        let mut tall_state = MenuState::new();
        let idle_out = emit_menu(node, 1, &tall_desc, &tall_state, ControlState::default()).0;
        assert_eq!(idle_out.surfaces.len(), 1);
        assert_eq!(idle_out.primitives.len(), 62);
        let track_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == track_node)
            .expect("overflowing menu track hit");
        let thumb_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == thumb_node)
            .expect("overflowing menu thumb hit");
        assert_eq!(track_hit.layer, HitLayer::TransientPopup);
        assert_eq!(thumb_hit.layer, HitLayer::TransientPopup);
        assert!(tall_desc.rect.contains_rect(&track_hit.bounds));
        assert!(tall_desc.rect.contains_rect(&thumb_hit.bounds));
        assert_eq!(idle_out.primitives[60].opacity(), 0.0);
        assert!((idle_out.primitives[61].size[0] - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01);

        tall_state.set_scrollbar_hovered(true);
        let hovered_out = emit_menu(node, 1, &tall_desc, &tall_state, ControlState::default()).0;
        assert_eq!(hovered_out.surfaces.len(), 1);
        assert_eq!(hovered_out.primitives.len(), 62);
        assert!(hovered_out.primitives[60].opacity() > 0.0);
        assert!((hovered_out.primitives[61].size[0] - SCROLLBAR_THUMB_WIDTH).abs() < 0.01);

        let track_click = Vec2::new(track_hit.bounds.center().x, track_hit.bounds.max().y - 4.0);
        assert!(
            tall_state.reduce_scrollbar_pointer(&tall_desc, ScrollPointerEvent::Press(track_click))
        );
        assert!(tall_state.scroll_offset().y > 0.0);

        let cur_thumb = tall_state.scrollbar_desc(&tall_desc).thumb_rect();
        let drag_start = cur_thumb.center();
        assert!(
            tall_state.reduce_scrollbar_pointer(&tall_desc, ScrollPointerEvent::Press(drag_start))
        );
        assert!(tall_state.is_dragging_scrollbar());
        assert!(tall_state.reduce_scrollbar_pointer(
            &tall_desc,
            ScrollPointerEvent::Drag(Vec2::new(drag_start.x, drag_start.y + 30.0))
        ));
        assert!(tall_state.reduce_scrollbar_pointer(&tall_desc, ScrollPointerEvent::Release));
        assert!(!tall_state.is_dragging_scrollbar());
    }

    #[test]
    fn menu_item_parses_shortcut_and_arbitrates_narrow_space() {
        let item =
            MenuItem::action("Very Long Menu Action Title").with_shortcut("Ctrl+Shift+P / F2");
        assert!(item.effective_shortcut_spec().is_some());

        let wide = arbitrate_row_shortcut(
            14.0,
            260.0,
            0.0,
            32.0,
            180.0,
            item.effective_shortcut_spec().as_ref(),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            None,
        );
        let wide_hint = wide.shortcut_hint.expect("wide menu keeps shortcut hint");
        assert!(wide.label_max_width + MENU_LABEL_SHORTCUT_GAP <= wide_hint.rect.origin.x);

        let narrow = arbitrate_row_shortcut(
            14.0,
            90.0,
            0.0,
            32.0,
            180.0,
            item.effective_shortcut_spec().as_ref(),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            None,
        );
        assert!(narrow.shortcut_hint.is_none());
        assert_eq!(narrow.label_max_width, 76.0);
    }

    #[test]
    fn menu_aligned_shortcut_column_left_aligns_different_lengths_and_isolates_hide() {
        let short_item = MenuItem::action("Settings").with_shortcut("Ctrl+,");
        let long_item = MenuItem::action("Command Palette").with_shortcut("Ctrl+Shift+P");
        let short_spec = short_item.effective_shortcut_spec().expect("short spec");
        let long_spec = long_item.effective_shortcut_spec().expect("long spec");

        let col_w = measure_shortcut_column_width(
            [&short_spec, &long_spec],
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            None,
        );
        assert!(col_w > 0.0);

        let content_left = 14.0;
        let content_right = 260.0;
        let short_arb = arbitrate_row_shortcut_aligned(
            content_left,
            content_right,
            0.0,
            32.0,
            56.0,
            Some(&short_spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            Some(col_w),
            None,
        );
        let long_arb = arbitrate_row_shortcut_aligned(
            content_left,
            content_right,
            32.0,
            32.0,
            120.0,
            Some(&long_spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            Some(col_w),
            None,
        );
        let short_hint = short_arb.shortcut_hint.expect("short hint visible");
        let long_hint = long_arb.shortcut_hint.expect("long hint visible");
        assert_eq!(short_hint.rect.origin.x, long_hint.rect.origin.x);
        assert!(
            content_left + short_arb.label_max_width + MENU_LABEL_SHORTCUT_GAP
                <= short_hint.rect.origin.x + 0.01
        );
        assert!(long_hint.rect.max().x <= content_right + 0.01);

        let f2_spec = MenuItem::action("Rename")
            .with_shortcut("F2")
            .effective_shortcut_spec()
            .expect("F2 spec");
        let chord_spec = MenuItem::action("Save All")
            .with_shortcut("Ctrl+K, Ctrl+S")
            .effective_shortcut_spec()
            .expect("chord spec");
        let f2_w = ShortcutHintDesc::from_spec(Rect::ZERO, f2_spec.clone())
            .with_dialect(KeyDisplayDialect::CompactSymbols)
            .with_size(KbdSize::Xs)
            .with_variant(KbdVariant::Plain)
            .compute_layout(None)
            .bounds
            .width();
        let chord_compact_w = ShortcutHintDesc::from_spec(Rect::ZERO, chord_spec.clone())
            .with_dialect(KeyDisplayDialect::CompactSymbols)
            .with_size(KbdSize::Xs)
            .with_variant(KbdVariant::Plain)
            .compute_layout(None)
            .bounds
            .width();
        assert!(chord_compact_w > f2_w + 4.0);
        let slot_cap = (f2_w + chord_compact_w) * 0.5;
        let narrow_col_w = measure_shortcut_column_width(
            [&f2_spec, &chord_spec],
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            None,
        );
        let narrow_right = content_left + MENU_MIN_LABEL_WIDTH + MENU_LABEL_SHORTCUT_GAP + slot_cap;
        let narrow_short = arbitrate_row_shortcut_aligned(
            content_left,
            narrow_right,
            0.0,
            32.0,
            56.0,
            Some(&f2_spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            Some(narrow_col_w),
            None,
        );
        let narrow_long = arbitrate_row_shortcut_aligned(
            content_left,
            narrow_right,
            32.0,
            32.0,
            120.0,
            Some(&chord_spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            Some(narrow_col_w),
            None,
        );
        assert!(narrow_long.shortcut_hint.is_none());
        assert!((narrow_long.label_max_width - (narrow_right - content_left)).abs() < 0.01);
        let ns_hint = narrow_short
            .shortcut_hint
            .expect("short F2 hint must stay visible in narrow slot");
        assert!((ns_hint.rect.origin.x - (narrow_right - slot_cap)).abs() < 0.01);
        assert!(ns_hint.rect.max().x <= narrow_right + 0.01);
    }

    #[test]
    fn menu_item_radio_dot_renders_and_expands_measured_width() {
        let plain_items = vec![
            MenuItem::action("Small"),
            MenuItem::action("Medium"),
            MenuItem::action("Large"),
        ];
        let radio_items = vec![
            MenuItem::radio("Small", true),
            MenuItem::action("Medium").with_radio(false),
            MenuItem::action("Large"),
        ];
        let plain_w = measure_menu_width(&plain_items, 1.0, 600.0);
        let radio_w = measure_menu_width(&radio_items, 1.0, 600.0);
        assert_eq!(MENU_INDICATOR_SLOT_WIDTH, 12.0);
        assert_eq!(MENU_INDICATOR_GAP, 6.0);
        assert_eq!(MENU_INDICATOR_ADVANCE, 18.0);
        assert!(
            ((radio_w - plain_w) - MENU_INDICATOR_ADVANCE).abs() < 0.01,
            "radio indicator column must add MENU_INDICATOR_ADVANCE to measured width"
        );

        let mut desc = MenuDesc::context_menu(Rect::new(40.0, 50.0, 220.0, 0.0), radio_items);
        desc.rect = Rect::new(40.0, 50.0, 220.0, desc.content_height());
        assert!(desc.has_indicator_column());
        assert!(!desc.has_icon_column());
        assert_eq!(desc.label_inset_x(), 10.0 + MENU_INDICATOR_ADVANCE);

        let idle_out = emit_menu(10, 1, &desc, &MenuState::new(), ControlState::default()).0;
        let mut hovered_state = MenuState::new();
        hovered_state.highlighted = Some(0);
        let hover_out = emit_menu(10, 1, &desc, &hovered_state, ControlState::default()).0;
        assert_eq!(idle_out.primitives.len(), hover_out.primitives.len());
        assert!(idle_out.icons.is_empty());

        let dots: Vec<&GpuPrimitiveInstance> = idle_out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && (p.size[0] - MENU_RADIO_DOT_SIZE).abs() < 0.01
                    && (p.size[1] - MENU_RADIO_DOT_SIZE).abs() < 0.01
                    && p.fill_token_or_uv == u32::from(Token::TEXT_PRIMARY.raw())
            })
            .collect();
        assert_eq!(
            dots.len(),
            1,
            "only radio == Some(true) row should emit a radio dot"
        );

        let pill_left = desc.rect.origin.x + MENU_PANEL_PADDING;
        let expected_dot_x =
            pill_left + 10.0 + (MENU_INDICATOR_SLOT_WIDTH - MENU_RADIO_DOT_SIZE) * 0.5;
        let row0 = desc.item_rect(0);
        let expected_dot_y = row0.origin.y + (row0.size.y - MENU_RADIO_DOT_SIZE) * 0.5;
        assert!((dots[0].local_pos[0] - expected_dot_x).abs() < 0.01);
        assert!((dots[0].local_pos[1] - expected_dot_y).abs() < 0.01);
        assert!(dots[0].local_pos[0] + dots[0].size[0] < pill_left + desc.label_inset_x());
    }

    #[test]
    fn menu_item_checked_and_widget_icon_coexist_without_overlap() {
        let icon_only = vec![
            MenuItem::action("Show Grid")
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Settings)),
            MenuItem::action("Other"),
        ];
        let both = vec![
            MenuItem::action("Show Grid")
                .checked(true)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Settings)),
            MenuItem::action("Other"),
        ];
        let icon_only_w = measure_menu_width(&icon_only, 1.0, 600.0);
        let both_w = measure_menu_width(&both, 1.0, 600.0);
        assert!(
            ((both_w - icon_only_w) - MENU_INDICATOR_ADVANCE).abs() < 0.01,
            "coexisting indicator and icon columns must reserve both widths"
        );

        let mut desc = MenuDesc::context_menu(Rect::new(20.0, 30.0, 260.0, 0.0), both);
        desc.rect = Rect::new(20.0, 30.0, 260.0, desc.content_height());
        assert!(desc.has_indicator_column());
        assert!(desc.has_icon_column());
        assert_eq!(
            desc.label_inset_x(),
            10.0 + MENU_INDICATOR_ADVANCE + MENU_ICON_SIZE + MENU_ICON_GAP
        );

        let out = emit_menu(20, 1, &desc, &MenuState::new(), ControlState::default()).0;
        assert_eq!(out.icons.len(), 2);

        let check_cmd = out
            .icons
            .iter()
            .find(|c| c.source == IconSource::fluent(FluentIcon::Check))
            .expect("checked row must emit FluentIcon::Check in indicator column");
        let widget_cmd = out
            .icons
            .iter()
            .find(|c| c.source == IconSource::fluent(FluentIcon::Settings))
            .expect("checked row with widget_icon must also emit its widget icon");

        assert_eq!(check_cmd.options.size, Some(MENU_CHECK_ICON_SIZE));
        assert_eq!(check_cmd.options.color, Token::TEXT_PRIMARY);
        assert_eq!(widget_cmd.options.size, Some(MENU_ICON_SIZE));

        let pill_left = desc.rect.origin.x + MENU_PANEL_PADDING;
        let expected_icon_x = pill_left + 10.0 + MENU_INDICATOR_ADVANCE;
        assert!((widget_cmd.rect.origin.x - expected_icon_x).abs() < 0.01);
        assert!(
            check_cmd.rect.max().x < widget_cmd.rect.origin.x,
            "check indicator and widget icon must not overlap"
        );
        assert!(
            widget_cmd.rect.max().x < pill_left + desc.label_inset_x(),
            "widget icon and label text must not overlap"
        );
    }

    #[test]
    fn menu_item_radio_and_widget_icon_coexist_without_overlap() {
        let items = vec![
            MenuItem::radio("Dark Theme", true)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Refresh)),
            MenuItem::radio("Light Theme", false)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Settings)),
        ];
        let mut desc = MenuDesc::context_menu(Rect::new(24.0, 36.0, 260.0, 0.0), items);
        desc.rect = Rect::new(24.0, 36.0, 260.0, desc.content_height());
        assert!(desc.has_indicator_column());
        assert!(desc.has_icon_column());

        let out = emit_menu(30, 1, &desc, &MenuState::new(), ControlState::default()).0;
        let dot = out
            .primitives
            .iter()
            .find(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && (p.size[0] - MENU_RADIO_DOT_SIZE).abs() < 0.01
                    && (p.size[1] - MENU_RADIO_DOT_SIZE).abs() < 0.01
                    && p.fill_token_or_uv == u32::from(Token::TEXT_PRIMARY.raw())
            })
            .expect("selected radio row must emit radio dot");

        let icon_row0 = out
            .icons
            .iter()
            .find(|c| c.source == IconSource::fluent(FluentIcon::Refresh))
            .expect("selected radio row must also emit widget icon");
        let icon_row1 = out
            .icons
            .iter()
            .find(|c| c.source == IconSource::fluent(FluentIcon::Settings))
            .expect("unselected radio row must still emit aligned widget icon");

        let pill_left = desc.rect.origin.x + MENU_PANEL_PADDING;
        assert!(
            dot.local_pos[0] + dot.size[0] < icon_row0.rect.origin.x,
            "radio dot and widget icon must not overlap"
        );
        assert!(
            (icon_row0.rect.origin.x - icon_row1.rect.origin.x).abs() < 0.01,
            "widget icons across selected and unselected radio rows must align"
        );
        assert!(
            icon_row0.rect.max().x < pill_left + desc.label_inset_x(),
            "widget icon and label text must not overlap"
        );
    }

    #[test]
    fn quick_actions_bar_layouts_uniformly_emits_independent_hits_and_constant_primitives() {
        let quick = vec![
            MenuQuickAction::new("qa.cut", "Cut", WidgetIcon::fluent(FluentIcon::Cut))
                .with_tooltip("Cut selection"),
            MenuQuickAction::new("qa.copy", "Copy", WidgetIcon::fluent(FluentIcon::Copy)),
            MenuQuickAction::new("qa.paste", "Paste", WidgetIcon::fluent(FluentIcon::Paste))
                .with_enabled(false),
        ];
        let items = vec![
            MenuItem::action("Open").with_id("open"),
            MenuItem::action("Delete").with_id("delete"),
        ];
        let mut desc = MenuDesc::context_menu(Rect::new(20.0, 30.0, 248.0, 0.0), items)
            .with_quick_actions(quick);
        let expected_h = MENU_PANEL_PADDING * 2.0
            + MENU_QUICK_BAR_HEIGHT
            + MENU_SEPARATOR_HEIGHT
            + CONTEXT_MENU_ITEM_HEIGHT * 2.0;
        assert_eq!(desc.content_height(), expected_h);
        desc.rect = Rect::new(20.0, 30.0, 248.0, expected_h);

        let bar = desc.quick_bar_rect().expect("quick bar rect");
        assert_eq!(bar.height(), MENU_QUICK_BAR_HEIGHT);
        assert_eq!(bar.width(), 248.0 - MENU_PANEL_PADDING * 2.0);

        let r0 = desc.quick_action_rect(0).expect("qa 0");
        let r1 = desc.quick_action_rect(1).expect("qa 1");
        let r2 = desc.quick_action_rect(2).expect("qa 2");
        assert!((r0.width() - r1.width()).abs() < 0.01);
        assert!((r1.width() - r2.width()).abs() < 0.01);
        assert!((r0.max().x - r1.origin.x).abs() < 0.01);
        assert!((r1.max().x - r2.origin.x).abs() < 0.01);

        assert_eq!(desc.quick_action_at(r0.center()), Some(0));
        assert_eq!(desc.quick_action_at(r1.center()), Some(1));
        assert_eq!(desc.quick_action_at(r2.center()), Some(2));
        assert_eq!(desc.item_at(r0.center()), None);

        let item0 = desc.item_rect(0);
        assert_eq!(
            item0.origin.y,
            30.0 + MENU_PANEL_PADDING + MENU_QUICK_BAR_HEIGHT + MENU_SEPARATOR_HEIGHT
        );
        assert_eq!(desc.item_at(item0.center()), Some(0));
        assert_eq!(desc.quick_action_at(item0.center()), None);

        let menu_key = 777u64;
        let state = MenuState::new();
        let idle_renders = vec![
            MenuQuickActionRender {
                label_glyphs: &[],
                phase: PointerPhase::Idle,
            },
            MenuQuickActionRender {
                label_glyphs: &[],
                phase: PointerPhase::Idle,
            },
            MenuQuickActionRender {
                label_glyphs: &[],
                phase: PointerPhase::Hovered,
            },
        ];
        let hover_renders = vec![
            MenuQuickActionRender {
                label_glyphs: &[],
                phase: PointerPhase::Hovered,
            },
            MenuQuickActionRender {
                label_glyphs: &[],
                phase: PointerPhase::Pressed,
            },
            MenuQuickActionRender {
                label_glyphs: &[],
                phase: PointerPhase::Pressed,
            },
        ];

        let idle_out = emit_menu_with_rows_and_quick_actions(
            menu_key,
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &idle_renders,
        )
        .0;
        let active_out = emit_menu_with_rows_and_quick_actions(
            menu_key,
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &hover_renders,
        )
        .0;
        assert_eq!(idle_out.primitives.len(), active_out.primitives.len());

        let qa0_node = menu_quick_action_node(menu_key, 0);
        let qa1_node = menu_quick_action_node(menu_key, 1);
        let qa2_node = menu_quick_action_node(menu_key, 2);
        assert!(idle_out.sub_hits.iter().any(|h| h.node == qa0_node));
        assert!(idle_out.sub_hits.iter().any(|h| h.node == qa1_node));
        assert!(!idle_out.sub_hits.iter().any(|h| h.node == qa2_node));

        let dividers = idle_out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
            })
            .count();
        assert_eq!(dividers, 3);

        assert!(active_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::HOVER.raw())
                && p.opacity() > 0.9
        }));
        assert!(active_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::PRESSED.raw())
                && p.opacity() > 0.9
        }));
    }

    #[test]
    fn loading_placeholder_is_non_interactive_and_emits_spinner_icon() {
        let placeholder = MenuItem::loading_placeholder("shell.loading", "Loading...");
        assert!(placeholder.is_loading());
        assert!(!placeholder.selectable());
        assert!(placeholder.is_keep_open());

        let mut desc = MenuDesc::context_menu(
            Rect::new(10.0, 10.0, 220.0, 0.0),
            vec![placeholder, MenuItem::action("Open").with_id("open")],
        );
        desc.rect = Rect::new(10.0, 10.0, 220.0, desc.content_height());

        let mut state = MenuState::new();
        assert_eq!(state.move_highlight(&desc, true), Some(1));

        let out = emit_menu(500, 1, &desc, &state, ControlState::default()).0;
        assert!(
            !out.sub_hits
                .iter()
                .any(|h| h.node == menu_item_node(500, 0))
        );
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.node == menu_item_node(500, 1))
        );
        assert!(out.icons.iter().any(|cmd| {
            matches!(
                cmd.source,
                IconSource::Animated(anim) if anim.preset == AnimatedIconPreset::Spinner
            ) && cmd.options.color == Token::TEXT_SECONDARY
        }));
    }

    #[test]
    fn lazy_submenu_reports_has_submenu_renders_chevron_and_supports_inline_rgba_icon() {
        let rgba = vec![255u8; 4 * 4 * 4];
        let item = MenuItem::action("Open with")
            .with_id("open_with")
            .with_widget_icon(WidgetIcon::source(IconSource::inline_rgba(4, 4, rgba)))
            .with_lazy_submenu(true);
        assert!(item.has_submenu());
        assert!(item.needs_lazy_submenu_load());
        assert!(!item.is_leaf());

        let mut desc = MenuDesc::context_menu(Rect::new(0.0, 0.0, 220.0, 0.0), vec![item]);
        desc.rect = Rect::new(0.0, 0.0, 220.0, desc.content_height());
        let out = emit_menu(600, 1, &desc, &MenuState::new(), ControlState::default()).0;
        assert!(
            out.icons
                .iter()
                .any(|c| c.source == IconSource::fluent(FluentIcon::ChevronRight)),
            "lazy submenu item must render trailing chevron arrow"
        );
        assert!(out.icons.iter().any(|c| {
            matches!(
                &c.source,
                IconSource::Image(img)
                    if matches!(
                        img.data,
                        unbound_icons::IconImageData::InlineRgba {
                            width: 4,
                            height: 4,
                            ..
                        }
                    )
            )
        }));
    }

    #[test]
    fn menu_item_slider_builders_quantization_geometry_and_disabled_hint() {
        let item = MenuItem::slider("opt.scale", "Scale", 0.0, 100.0, 5.0, 47.0)
            .with_value_label("45%")
            .with_disabled_hint("Locked")
            .with_icon(WidgetIcon::fluent(FluentIcon::Settings));

        assert!(item.is_slider());
        assert!(item.is_keep_open());
        assert!(item.selectable());
        assert!(!item.has_submenu());
        assert_eq!(item.id, Some(MenuItemId::new("opt.scale")));
        let spec = item.slider_spec().expect("slider spec");
        assert!((spec.value - 45.0).abs() < 1e-4);
        assert_eq!(spec.display_trailing_text(false), "45%");
        assert_eq!(spec.display_trailing_text(true), "Locked");
        assert!((spec.step_delta(1) - 50.0).abs() < 1e-4);
        assert!((spec.step_delta(-1) - 40.0).abs() < 1e-4);

        let disabled_item = MenuItem::slider("opt.locked", "Locked", 0.0, 10.0, 1.0, 5.0)
            .with_disabled(true)
            .with_disabled_hint("Unavailable");
        assert!(!disabled_item.selectable());
        assert_eq!(
            disabled_item
                .slider_spec()
                .expect("disabled slider spec")
                .display_trailing_text(true),
            "Unavailable"
        );

        let width = measure_menu_width(&[item.clone(), disabled_item.clone()], 180.0, 360.0);
        assert!(width >= MENU_SLIDER_MIN_WIDTH);

        let mut desc = MenuDesc::context_menu(
            Rect::new(20.0, 40.0, width, 0.0),
            vec![
                item,
                disabled_item,
                MenuItem::action("Reset").with_id("opt.reset"),
            ],
        );
        desc.rect = Rect::new(20.0, 40.0, width, desc.content_height());

        assert!((desc.item_rect(0).height() - MENU_SLIDER_ITEM_HEIGHT).abs() < 1e-4);
        assert!((desc.item_rect(1).height() - MENU_SLIDER_ITEM_HEIGHT).abs() < 1e-4);
        assert!((desc.item_rect(2).height() - CONTEXT_MENU_ITEM_HEIGHT).abs() < 1e-4);
        assert!(desc.slider_track_rect_at(2, 0.0).is_none());

        let track = desc
            .slider_track_rect_at(0, 0.0)
            .expect("slider 0 track rect");
        assert!(track.width() > 0.0);
        assert!((track.height() - MENU_SLIDER_TRACK_HEIGHT).abs() < 1e-4);
        assert!(
            (desc
                .slider_value_from_pointer_x(0, 0.0, track.origin.x - 50.0)
                .unwrap()
                - 0.0)
                .abs()
                < 1e-4
        );
        assert!(
            (desc
                .slider_value_from_pointer_x(0, 0.0, track.max().x + 50.0)
                .unwrap()
                - 100.0)
                .abs()
                < 1e-4
        );
        assert!(
            (desc
                .slider_value_from_pointer_x(0, 0.0, track.origin.x + track.width() * 0.52)
                .unwrap()
                - 50.0)
                .abs()
                < 1e-4
        );
    }

    #[test]
    fn menu_item_slider_preserves_24_state_stable_shape_and_disabled_tokens() {
        let mut desc = MenuDesc::context_menu(
            Rect::new(10.0, 10.0, 240.0, 0.0),
            vec![
                MenuItem::slider("opt.gain", "Gain", 0.0, 100.0, 10.0, 50.0),
                MenuItem::slider("opt.muted", "Muted", 0.0, 100.0, 10.0, 30.0)
                    .with_disabled(true)
                    .with_disabled_hint("Muted"),
            ],
        );
        desc.rect = Rect::new(10.0, 10.0, 240.0, desc.content_height());

        let state = MenuState::new();
        let baseline = emit_menu(700, 1, &desc, &state, ControlState::default())
            .0
            .primitives
            .len();

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let ctrl = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let count = emit_menu(700, 1, &desc, &state, ctrl).0.primitives.len();
                        assert_eq!(
                            count, baseline,
                            "menu with slider must keep constant primitive count for {ctrl:?}"
                        );
                    }
                }
            }
        }

        let enabled_out = emit_menu(700, 1, &desc, &state, ControlState::default()).0;
        assert!(
            enabled_out
                .sub_hits
                .iter()
                .any(|h| h.node == menu_item_node(700, 0))
        );
        assert!(
            !enabled_out
                .sub_hits
                .iter()
                .any(|h| h.node == menu_item_node(700, 1))
        );
        assert!(
            enabled_out
                .primitives
                .iter()
                .any(|p| { p.fill_token_or_uv == u32::from(Token::CONTROL_TRACK.raw()) })
        );
        assert!(
            enabled_out
                .primitives
                .iter()
                .any(|p| { p.fill_token_or_uv == u32::from(Token::SLIDER_TRACK_DISABLED.raw()) })
        );
        assert!(
            enabled_out
                .primitives
                .iter()
                .any(|p| { p.fill_token_or_uv == u32::from(Token::SLIDER_THUMB_DISK.raw()) })
        );
        assert_eq!(desc.item_a11y(0).expect("slider a11y").role, Role::Slider);
    }

    #[test]
    fn context_menu_win11_size_tokens_match_baseline() {
        assert_eq!(CONTEXT_MENU_ITEM_HEIGHT, 36.0);
        assert_eq!(MENU_PANEL_PADDING, 4.0);
        assert_eq!(MENU_QUICK_BAR_HEIGHT, 56.0);
        assert_eq!(MENU_QUICK_ACTION_ICON_SIZE, 18.0);
        assert_eq!(MENU_QUICK_ACTION_LABEL_SIZE, 12.0);
        assert_eq!(MENU_QUICK_ACTION_MIN_WIDTH, 60.0);
        assert_eq!(
            5.0 * MENU_QUICK_ACTION_MIN_WIDTH + MENU_PANEL_PADDING * 2.0,
            308.0
        );
    }
    #[test]
    fn menu_indicator_column_collapses_when_all_inactive_and_expands_to_18px_when_active() {
        let icon = WidgetIcon::fluent(FluentIcon::Settings);
        let plain_items = vec![
            MenuItem::action("History").with_widget_icon(icon.clone()),
            MenuItem::action("Tasks").with_widget_icon(icon.clone()),
        ];
        let inactive_items = vec![
            MenuItem::action("History")
                .checked(false)
                .with_widget_icon(icon.clone()),
            MenuItem::action("Tasks")
                .with_radio(false)
                .with_widget_icon(icon.clone()),
        ];
        let active_items = vec![
            MenuItem::action("History")
                .checked(true)
                .with_widget_icon(icon.clone()),
            MenuItem::action("Tasks")
                .with_radio(false)
                .with_widget_icon(icon),
        ];

        let plain_w = measure_menu_width(&plain_items, 1.0, 600.0);
        let inactive_w = measure_menu_width(&inactive_items, 1.0, 600.0);
        let active_w = measure_menu_width(&active_items, 1.0, 600.0);
        assert!(
            (inactive_w - plain_w).abs() < 0.01,
            "all-false checked/radio items must collapse indicator column in measured width"
        );
        assert!(
            ((active_w - inactive_w) - MENU_INDICATOR_ADVANCE).abs() < 0.01,
            "an active non-switch checked item must expand width by MENU_INDICATOR_ADVANCE (18px)"
        );

        let mut inactive_desc =
            MenuDesc::context_menu(Rect::new(20.0, 30.0, 260.0, 0.0), inactive_items);
        inactive_desc.rect = Rect::new(20.0, 30.0, 260.0, inactive_desc.content_height());
        assert!(!inactive_desc.has_indicator_column());
        assert_eq!(
            inactive_desc.label_inset_x(),
            10.0 + MENU_ICON_SIZE + MENU_ICON_GAP
        );
        let inactive_out = emit_menu(
            810,
            1,
            &inactive_desc,
            &MenuState::new(),
            ControlState::default(),
        )
        .0;
        let pill_left = inactive_desc.rect.origin.x + MENU_PANEL_PADDING;
        assert!(
            (inactive_out.icons[0].rect.origin.x - (pill_left + 10.0)).abs() < 0.01,
            "collapsed menu icon must sit at compact 16px left inset (6px panel + 10px pill)"
        );

        let mut active_desc =
            MenuDesc::context_menu(Rect::new(20.0, 30.0, 260.0, 0.0), active_items);
        active_desc.rect = Rect::new(20.0, 30.0, 260.0, active_desc.content_height());
        assert!(active_desc.has_indicator_column());
        assert_eq!(
            active_desc.label_inset_x(),
            10.0 + 18.0 + MENU_ICON_SIZE + MENU_ICON_GAP
        );
    }

    #[test]
    fn menu_item_switch_renders_trailing_toggle_pill_with_zero_shift_and_stable_shape() {
        let icon = WidgetIcon::fluent(FluentIcon::Settings);
        let plain_items = vec![MenuItem::action("Show Grid").with_widget_icon(icon.clone())];
        let switch_off_items = vec![
            MenuItem::switch("opt.grid", "Show Grid", false).with_widget_icon(icon.clone()),
            MenuItem::switch("opt.snap", "Snap to Grid", false)
                .with_widget_icon(icon.clone())
                .with_shortcut("Ctrl+G")
                .with_submenu(vec![MenuItem::action("Nested")]),
        ];
        let switch_on_items = vec![
            MenuItem::switch("opt.grid", "Show Grid", true).with_widget_icon(icon.clone()),
            MenuItem::switch("opt.snap", "Snap to Grid", false)
                .with_widget_icon(icon.clone())
                .with_shortcut("Ctrl+G")
                .with_submenu(vec![MenuItem::action("Nested")]),
        ];

        let plain_w = measure_menu_width(&plain_items, 1.0, 600.0);
        let switch_single_w = measure_menu_width(&switch_off_items[..1], 1.0, 600.0);
        let expected_delta = (MENU_SWITCH_PILL_WIDTH + MENU_SWITCH_PILL_GAP) - 8.0;
        assert!(
            ((switch_single_w - plain_w) - expected_delta).abs() < 0.01,
            "switch row must reserve Toggle Pill width and gap in measure_menu_width"
        );
        let off_w = measure_menu_width(&switch_off_items, 1.0, 600.0);
        let on_w = measure_menu_width(&switch_on_items, 1.0, 600.0);
        assert!(
            (off_w - on_w).abs() < 0.01,
            "toggling switch state must not change measured menu width"
        );

        let mut off_desc =
            MenuDesc::context_menu(Rect::new(20.0, 30.0, 260.0, 0.0), switch_off_items);
        off_desc.rect = Rect::new(20.0, 30.0, 260.0, off_desc.content_height());
        let mut on_desc =
            MenuDesc::context_menu(Rect::new(20.0, 30.0, 260.0, 0.0), switch_on_items);
        on_desc.rect = Rect::new(20.0, 30.0, 260.0, on_desc.content_height());

        assert!(!off_desc.has_indicator_column());
        assert!(!on_desc.has_indicator_column());
        assert_eq!(off_desc.label_inset_x(), on_desc.label_inset_x());

        let state = MenuState::new();
        let off_out = emit_menu(820, 1, &off_desc, &state, ControlState::default()).0;
        let on_out = emit_menu(820, 1, &on_desc, &state, ControlState::default()).0;

        assert!((off_out.icons[0].rect.origin.x - on_out.icons[0].rect.origin.x).abs() < 0.01);
        assert!(
            !on_out
                .icons
                .iter()
                .any(|c| c.source == IconSource::fluent(FluentIcon::Check)),
            "switch item must never emit a left-column check icon"
        );
        assert!(
            !on_out
                .icons
                .iter()
                .any(|c| c.source == IconSource::fluent(FluentIcon::ChevronRight)),
            "trailing slot priority must prefer switch Toggle Pill over submenu chevron"
        );

        let count_tracks = |out: &WidgetOutput| {
            out.primitives
                .iter()
                .filter(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && (p.size[0] - MENU_SWITCH_PILL_WIDTH).abs() < 0.01
                        && (p.size[1] - MENU_SWITCH_PILL_HEIGHT).abs() < 0.01
                })
                .count()
        };
        fn collect_knobs(out: &WidgetOutput) -> Vec<&GpuPrimitiveInstance> {
            out.primitives
                .iter()
                .filter(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && (p.size[0] - MENU_SWITCH_KNOB_SIZE).abs() < 0.01
                        && (p.size[1] - MENU_SWITCH_KNOB_SIZE).abs() < 0.01
                })
                .collect()
        }
        assert_eq!(count_tracks(&off_out), 2);
        assert_eq!(count_tracks(&on_out), 2);
        let off_knobs = collect_knobs(&off_out);
        let on_knobs = collect_knobs(&on_out);
        assert_eq!(off_knobs.len(), 2);
        assert_eq!(on_knobs.len(), 2);
        assert!(
            on_knobs[0].local_pos[0] > off_knobs[0].local_pos[0],
            "switch knob must slide right when toggled on"
        );

        let baseline_count = off_out.primitives.len();
        assert_eq!(on_out.primitives.len(), baseline_count);
        for target_desc in [&off_desc, &on_desc] {
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for disabled in [false, true] {
                    let row_renders = vec![
                        MenuItemRenderRow {
                            label_glyphs: &[],
                            shortcut_glyphs: &[],
                            phase,
                        },
                        MenuItemRenderRow {
                            label_glyphs: &[],
                            shortcut_glyphs: &[],
                            phase: PointerPhase::Idle,
                        },
                    ];
                    let ctrl = ControlState {
                        phase,
                        disabled,
                        ..ControlState::default()
                    };
                    let (out, _) =
                        emit_menu_with_rows(820, 1, target_desc, &state, ctrl, &row_renders);
                    assert_eq!(
                        out.primitives.len(),
                        baseline_count,
                        "switch menu must preserve constant primitive count for phase={phase:?}, disabled={disabled}"
                    );
                }
            }
        }

        let row0 = on_desc.item_rect(0);
        let pill = Rect::new(
            row0.origin.x + MENU_PANEL_PADDING,
            row0.origin.y + 2.0,
            (row0.size.x - MENU_PANEL_PADDING * 2.0).max(0.0),
            (row0.size.y - 4.0).max(0.0),
        );
        let label_left = pill.origin.x + on_desc.label_inset_x();
        let content_right = row_content_right(pill.max().x, label_left, &on_desc.items[0]);
        let track = switch_track_rect(pill, row0);
        assert!(
            content_right + MENU_SWITCH_PILL_GAP <= track.origin.x + 0.01,
            "truncated label right boundary must stay clear of the switch Toggle Pill"
        );

        let mixed_items = vec![
            MenuItem::action("Active Check").checked(true),
            MenuItem::switch("opt.mixed", "Mixed Switch", true).with_widget_icon(icon),
        ];
        let mut mixed_desc = MenuDesc::context_menu(Rect::new(20.0, 30.0, 260.0, 0.0), mixed_items);
        mixed_desc.rect = Rect::new(20.0, 30.0, 260.0, mixed_desc.content_height());
        assert!(mixed_desc.has_indicator_column());
        let mixed_out = emit_menu(821, 1, &mixed_desc, &state, ControlState::default()).0;
        let check_icons = mixed_out
            .icons
            .iter()
            .filter(|c| c.source == IconSource::fluent(FluentIcon::Check))
            .count();
        assert_eq!(
            check_icons, 1,
            "only the non-switch active checked row may draw FluentIcon::Check in the left column"
        );
    }

    #[test]
    fn menu_item_radio_icon_and_shortcut_coexist_without_regression() {
        let items = vec![
            MenuItem::radio("Details", true)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Settings))
                .with_shortcut("Ctrl+Shift+1"),
            MenuItem::radio("Tiles", false)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Refresh))
                .with_shortcut("Ctrl+Shift+2"),
        ];
        let width = measure_menu_width(&items, 180.0, 420.0);
        let mut desc = MenuDesc::context_menu(Rect::new(20.0, 30.0, width, 0.0), items);
        desc.rect = Rect::new(20.0, 30.0, width, desc.content_height());

        assert!(desc.has_indicator_column());
        assert!(desc.has_icon_column());
        assert_eq!(
            desc.label_inset_x(),
            10.0 + MENU_INDICATOR_ADVANCE + MENU_ICON_SIZE + MENU_ICON_GAP
        );

        let row0 = desc.item_rect(0);
        let pill_left = row0.origin.x + MENU_PANEL_PADDING;
        let pill_right = row0.max().x - MENU_PANEL_PADDING;
        let label_left = pill_left + desc.label_inset_x();
        let content_right = row_content_right(pill_right, label_left, &desc.items[0]);
        let spec = desc.items[0]
            .effective_shortcut_spec()
            .expect("radio item shortcut spec");
        let arb = arbitrate_row_shortcut(
            label_left,
            content_right,
            row0.origin.y,
            row0.size.y,
            48.0,
            Some(&spec),
            KeyDisplayDialect::Windows,
            KbdSize::Xs,
            KbdVariant::Plain,
            10,
            None,
        );
        let hint = arb
            .shortcut_hint
            .expect("shortcut hint must remain visible alongside radio and icon");
        assert!(
            label_left + arb.label_max_width + MENU_LABEL_SHORTCUT_GAP <= hint.rect.origin.x + 0.01
        );
        assert!(hint.rect.max().x <= content_right + 0.01);
    }

    #[test]
    fn menu_slider_track_is_symmetrically_inset_10px_and_matches_pointer_hit() {
        let items = vec![
            MenuItem::action("Active Mode")
                .checked(true)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Settings)),
            MenuItem::slider("opt.speed", "Preview Speed", 0.0, 100.0, 5.0, 50.0)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::Refresh)),
        ];
        let mut desc = MenuDesc::context_menu(Rect::new(20.0, 40.0, 260.0, 0.0), items);
        desc.rect = Rect::new(20.0, 40.0, 260.0, desc.content_height());
        assert!(desc.has_indicator_column());
        assert!(desc.has_icon_column());

        let row = desc.item_rect(1);
        let pill_left = row.origin.x + MENU_PANEL_PADDING;
        let pill_right = row.max().x - MENU_PANEL_PADDING;
        let half_thumb = MENU_SLIDER_THUMB_SIZE * 0.5;
        let track = desc
            .slider_track_rect_at(1, 0.0)
            .expect("slider track rect");

        let left_margin = (track.origin.x - half_thumb) - pill_left;
        let right_margin = pill_right - (track.max().x + half_thumb);
        assert!(
            (left_margin - 10.0).abs() < 0.01,
            "slider track left margin must be 10px independent of indicator/icon columns"
        );
        assert!(
            (right_margin - 10.0).abs() < 0.01,
            "slider track right margin must be 10px"
        );
        assert!((left_margin - right_margin).abs() < 0.01);

        assert!(
            (desc
                .slider_value_from_pointer_x(1, 0.0, track.origin.x)
                .unwrap()
                - 0.0)
                .abs()
                < 1e-4
        );
        assert!(
            (desc
                .slider_value_from_pointer_x(1, 0.0, track.origin.x + track.width() * 0.5)
                .unwrap()
                - 50.0)
                .abs()
                < 1e-4
        );
        assert!(
            (desc
                .slider_value_from_pointer_x(1, 0.0, track.max().x)
                .unwrap()
                - 100.0)
                .abs()
                < 1e-4
        );
    }

    #[test]
    fn menu_desc_defaults_to_none_motion_and_supports_with_motion() {
        let items = vec![MenuItem::action("Open")];
        let basic = MenuDesc::new(Rect::new(0.0, 0.0, 200.0, 0.0), items.clone());
        assert_eq!(basic.motion, OverlayMotionKind::None);

        let ctx = MenuDesc::context_menu(Rect::new(0.0, 0.0, 200.0, 0.0), items);
        assert_eq!(ctx.motion, OverlayMotionKind::None);

        let slide = ctx.clone().with_motion(OverlayMotionKind::PopupSlide);
        assert_eq!(slide.motion, OverlayMotionKind::PopupSlide);

        let fade = ctx.with_motion(OverlayMotionKind::Fade);
        assert_eq!(fade.motion, OverlayMotionKind::Fade);
    }

    fn make_test_text_ctx() -> (unbound_text::TextEngine, unbound_text::GlyphCache) {
        (
            unbound_text::TextEngine::new(),
            unbound_text::GlyphCache::new(),
        )
    }

    #[test]
    fn menu_footer_none_has_zero_overhead_and_preserves_primitive_count() {
        let items = vec![
            MenuItem::action("Open").with_id("open"),
            MenuItem::action("Rename").with_id("rename"),
        ];
        let mut desc = MenuDesc::context_menu(Rect::new(20.0, 20.0, 220.0, 0.0), items);
        let h = desc.content_height();
        desc.rect.size.y = h;
        assert_eq!(desc.footer_height(), 0.0);
        assert!(desc.footer_rect().is_none());
        assert!(desc.footer_keyboard_rect().is_none());

        let state = MenuState::new();
        let (mut eng, mut cache) = make_test_text_ctx();
        let mut tctx = TextCtx {
            engine: &mut eng,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let (out_legacy, _) = emit_menu_with_quick_actions_text_ctx(
            501,
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &[],
            14.0,
            &mut tctx,
        );
        let mut pop_state = NestedHoverPopoverState::new();
        pop_state.open = true;
        let (out_new, _) = emit_menu_with_quick_actions_and_footer_text_ctx(
            501,
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &[],
            14.0,
            &mut tctx,
            Some(&mut pop_state),
        );
        assert_eq!(out_legacy.primitives.len(), out_new.primitives.len());
        assert!(out_new.overlays.is_empty());
        assert!(
            !pop_state.open,
            "missing footer must close stale popover state"
        );
    }

    #[test]
    fn menu_footer_geometry_scroll_isolation_and_hit_clipping() {
        let items: Vec<MenuItem> = (0..10)
            .map(|i| MenuItem::action(format!("Action {i}")).with_id(format!("act.{i}")))
            .collect();
        let footer = MenuFooter::new()
            .with_shortcut_popover_title("Menu Shortcuts")
            .with_shortcuts(vec![crate::ShortcutHintItem::new("Open", "Enter")]);
        let mut desc = MenuDesc::context_menu(Rect::new(10.0, 10.0, 220.0, 180.0), items)
            .with_footer(footer);
        desc.viewport = Some(Rect::new(0.0, 0.0, 800.0, 600.0));

        assert!((desc.footer_height() - 37.0).abs() < 0.01);
        let divider = desc.footer_divider_rect().expect("footer divider");
        let footer_rect = desc.footer_rect().expect("footer rect");
        let kb_rect = desc.footer_keyboard_rect().expect("keyboard button rect");
        let list_vp = desc.list_viewport_rect();

        assert!((divider.height() - 1.0).abs() < 0.01);
        assert!((footer_rect.height() - 36.0).abs() < 0.01);
        assert!((list_vp.max().y - divider.origin.y).abs() < 0.01);
        assert!((kb_rect.width() - 28.0).abs() < 0.01);
        assert!((kb_rect.height() - 28.0).abs() < 0.01);
        assert!((footer_rect.max().x - kb_rect.max().x - 6.0).abs() < 0.01);

        assert!(desc.item_at(divider.center()).is_none());
        assert!(desc.item_at(footer_rect.center()).is_none());
        assert!(desc.item_at(kb_rect.center()).is_none());

        let mut state = MenuState::new();
        assert!(state.ensure_scroll(&desc));
        state.scroll_by(&desc, unbound_math::Vec2::new(0.0, 10_000.0));
        let expected_max_scroll = desc.list_content_height() - list_vp.height();
        assert!((state.scroll_offset().y - expected_max_scroll).abs() < 0.5);
        let bar = state.scrollbar_desc(&desc);
        assert!(
            bar.track_rect().max().y <= divider.origin.y + 0.01,
            "scrollbar track must stay strictly above footer divider"
        );

        let (mut eng, mut cache) = make_test_text_ctx();
        let mut tctx = TextCtx {
            engine: &mut eng,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut pop_state = NestedHoverPopoverState::new();
        let (out, _) = emit_menu_with_quick_actions_and_footer_text_ctx(
            502,
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &[],
            14.0,
            &mut tctx,
            Some(&mut pop_state),
        );
        assert_eq!(out.clips.len(), 1);
        assert!(
            out.primitives
                .iter()
                .any(|p| p.clip_idx == CLIP_NONE
                    && p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
                    && (p.local_pos[1] - divider.origin.y).abs() < 0.5),
            "footer divider must remain unclipped"
        );
        for hit in &out.sub_hits {
            if hit.node == menu_footer_keyboard_node(502) {
                assert_eq!(hit.bounds, kb_rect);
            } else {
                assert!(
                    hit.bounds.max().y <= divider.origin.y + 0.01,
                    "item/scrollbar sub-hit must not overlap footer"
                );
            }
        }
    }

    #[test]
    fn menu_footer_convergence_semantics_and_constant_trigger_slot() {
        let items = vec![
            MenuItem::action("Expand All").with_id("expand"),
            MenuItem::action("Collapse All").with_id("collapse"),
        ];
        let footer = MenuFooter::new()
            .with_caption("Fallback caption converged into popover")
            .with_shortcut_popover_title("Panel Shortcuts")
            .with_shortcuts(vec![
                crate::ShortcutHintItem::new("Solo / Invert", "Alt+Left Click"),
                crate::ShortcutHintItem::new("Expand / Collapse", "Enter / Space"),
            ]);
        let mut desc =
            MenuDesc::context_menu(Rect::new(40.0, 40.0, 240.0, 0.0), items.clone())
                .with_footer(footer);
        desc.rect.size.y = desc.content_height();
        desc.viewport = Some(Rect::new(0.0, 0.0, 960.0, 640.0));

        let state = MenuState::new();
        let (mut eng, mut cache) = make_test_text_ctx();
        let mut tctx = TextCtx {
            engine: &mut eng,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut pop_state = NestedHoverPopoverState::new();
        let (out_idle, _) = emit_menu_with_quick_actions_and_footer_text_ctx(
            503,
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &[],
            14.0,
            &mut tctx,
            Some(&mut pop_state),
        );
        assert!(out_idle.overlays.is_empty());
        let kb_rect = desc.footer_keyboard_rect().expect("kb rect");
        let footer_rect = desc.footer_rect().expect("footer rect");
        let footer_glyphs = out_idle
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph && p.local_pos[1] >= footer_rect.origin.y)
            .count();
        assert_eq!(footer_glyphs, 0);

        assert!(pop_state.update_pointer(kb_rect.center(), 1000));
        assert!(pop_state.open);
        let (out_open, _) = emit_menu_with_quick_actions_and_footer_text_ctx(
            503,
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &[],
            14.0,
            &mut tctx,
            Some(&mut pop_state),
        );
        assert_eq!(
            out_idle.primitives.len(),
            out_open.primitives.len(),
            "hovering footer keyboard trigger must preserve constant primary primitive count"
        );
        assert_eq!(out_open.overlays.len(), 1);
        assert_eq!(out_open.overlays[0].nested_level, 1);
        assert_eq!(
            out_open.overlays[0].key,
            menu_footer_shortcut_popover_key(503)
        );
        assert!(
            out_open.overlays[0].surface_chrome.is_some(),
            "nested shortcut popover must use SurfaceChrome::overlay"
        );

        let caption_only = MenuFooter::new().with_caption("Caption only hint");
        let mut cap_desc =
            MenuDesc::context_menu(Rect::new(40.0, 40.0, 240.0, 0.0), items).with_footer(caption_only);
        cap_desc.rect.size.y = cap_desc.content_height();
        assert!(cap_desc.footer_keyboard_rect().is_none());
        let cap_footer_rect = cap_desc.footer_rect().expect("cap footer rect");
        let (out_cap, _) = emit_menu_with_quick_actions_and_footer_text_ctx(
            504,
            1,
            &cap_desc,
            &state,
            ControlState::default(),
            &[],
            &[],
            14.0,
            &mut tctx,
            Some(&mut pop_state),
        );
        assert!(!pop_state.open);
        assert!(out_cap.overlays.is_empty());
        assert!(
            !out_cap
                .sub_hits
                .iter()
                .any(|h| h.node == menu_footer_keyboard_node(504))
        );
        assert!(
            out_cap
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Glyph
                    && p.local_pos[1] >= cap_footer_rect.origin.y),
            "caption-only footer should render fallback caption glyphs"
        );
    }

    #[test]
    fn menu_selected_item_uses_selection_indicator_and_preserves_d_class_items() {
        let state = MenuState::new();
        let rect = Rect::new(40.0, 40.0, 220.0, 0.0);

        let mut unselected_desc = MenuDesc::context_menu(
            rect,
            vec![
                MenuItem::action("Plain Command"),
                MenuItem::action("Checked Item").checked(true),
                MenuItem::radio("Radio Item", true),
                MenuItem::switch("sw_1", "Switch Item", true),
            ],
        );
        unselected_desc.rect.size.y = unselected_desc.content_height();
        let (d_out, _) = emit_menu(601, 1, &unselected_desc, &state, ControlState::default());
        let visible_indicators = d_out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && (p.size[0] - 3.0).abs() < 0.01
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && p.opacity() > 0.0
            })
            .count();
        assert_eq!(
            visible_indicators, 0,
            "D-class plain/checked/radio/switch items must never light up a left selection indicator"
        );

        let mut selected_desc = MenuDesc::context_menu(
            rect,
            vec![
                MenuItem::action("Option A").selected(true),
                MenuItem::action("Option B").selected(true).disabled(),
                MenuItem::action("Option C"),
            ],
        );
        selected_desc.rect.size.y = selected_desc.content_height();
        let mut plain_desc = MenuDesc::context_menu(
            rect,
            vec![
                MenuItem::action("Option A"),
                MenuItem::action("Option B").disabled(),
                MenuItem::action("Option C"),
            ],
        );
        plain_desc.rect.size.y = plain_desc.content_height();

        let (sel_out, _) = emit_menu(602, 1, &selected_desc, &state, ControlState::default());
        let (plain_out, _) = emit_menu(602, 1, &plain_desc, &state, ControlState::default());
        assert_eq!(
            sel_out.primitives.len(),
            plain_out.primitives.len(),
            "selection indicator must occupy a constant 1-primitive slot"
        );

        assert_eq!(sel_out.primitives[0].fill_token_or_uv, u32::from(Token::NAV_SELECTED.raw()));
        assert!((sel_out.primitives[0].opacity() - 1.0).abs() < 0.01);
        let row0_ind = sel_out.primitives[2];
        assert_eq!(row0_ind.prim_type(), PrimType::RoundedRect);
        assert_eq!(row0_ind.fill_token_or_uv, u32::from(Token::PRIMARY.raw()));
        assert!((row0_ind.size[0] - 3.0).abs() < 0.01);
        assert!((row0_ind.size[1] - 16.0).abs() < 0.01);
        assert!((row0_ind.opacity() - 1.0).abs() < 0.01);

        assert_eq!(sel_out.primitives[3].fill_token_or_uv, u32::from(Token::NAV_SELECTED.raw()));
        let row1_ind = sel_out.primitives[5];
        assert_eq!(row1_ind.fill_token_or_uv, u32::from(Token::PRIMARY.raw()));
        assert!((row1_ind.opacity() - 0.30).abs() < 0.02);

        assert_eq!(sel_out.primitives[8].opacity(), 0.0);
    }

    #[test]
    fn menu_desc_density_and_resolved_theme_context_menu_overrides() {
        let items = vec![
            MenuItem::action("Cut").with_id("cut"),
            MenuItem::action("Copy").with_id("copy"),
            MenuItem::action("Paste").with_id("paste"),
        ];

        let compact = MenuDesc::context_menu(Rect::new(0.0, 0.0, 180.0, 0.0), items.clone())
            .with_density(unbound_theme::ResolvedDensity::for_preset(
                unbound_theme::ThemeDensityPreset::Compact,
            ));
        let standard = MenuDesc::context_menu(Rect::new(0.0, 0.0, 180.0, 0.0), items.clone())
            .with_density(unbound_theme::ResolvedDensity::for_preset(
                unbound_theme::ThemeDensityPreset::Standard,
            ));
        let comfortable = MenuDesc::context_menu(Rect::new(0.0, 0.0, 180.0, 0.0), items.clone())
            .with_density(unbound_theme::ResolvedDensity::for_preset(
                unbound_theme::ThemeDensityPreset::Comfortable,
            ));
        assert!(compact.item_height < standard.item_height);
        assert!(standard.item_height < comfortable.item_height);
        assert!(compact.panel_padding() < standard.panel_padding());
        assert!(standard.panel_padding() < comfortable.panel_padding());
        assert!(compact.item_padding_x() < standard.item_padding_x());
        assert!(standard.item_padding_x() < comfortable.item_padding_x());
        assert!(compact.content_height() < standard.content_height());
        assert!(standard.content_height() < comfortable.content_height());

        let mut theme_file = unbound_theme::ThemeFile::new(unbound_theme::ThemeMeta::new(
            "ctx-menu-test",
            "ContextMenu Test",
        ));
        theme_file.density.preset = Some(unbound_theme::ThemeDensityPreset::Comfortable);
        theme_file.widgets.insert(
            unbound_theme::ThemeWidgetKind::ContextMenu.name().to_owned(),
            unbound_theme::ThemeWidgetStylePatch {
                bg: Some("CUSTOM_12".to_owned()),
                bg_hover: Some("CUSTOM_13".to_owned()),
                border: Some("CUSTOM_14".to_owned()),
                radius: Some(14.0),
                border_width: Some(2.0),
                padding_x: Some(16.0),
                padding_y: Some(7.0),
                height: Some(38.0),
                ..unbound_theme::ThemeWidgetStylePatch::default()
            },
        );
        for theme_kind in [
            unbound_theme::ThemeKind::Dark,
            unbound_theme::ThemeKind::Light,
            unbound_theme::ThemeKind::HighContrast,
        ] {
            let resolve_ctx = unbound_theme::ThemeResolveContext::new(
                unbound_theme::AccessibilityContext::new(theme_kind, true),
                unbound_theme::CornerContext::default(),
                1.0,
            );
            let (resolved, _) = unbound_theme::resolve_theme_file(
                &theme_file,
                &unbound_theme::ThemeSet::default_set(),
                resolve_ctx,
            );
            let mut desc = MenuDesc::context_menu(Rect::new(0.0, 0.0, 200.0, 0.0), items.clone())
                .apply_resolved_theme(&resolved);
            desc.rect.size.y = desc.content_height();
            assert!((desc.radius - 14.0).abs() < 0.01);
            assert!((desc.item_height - 38.0).abs() < 0.01);
            assert!((desc.panel_padding() - 7.0).abs() < 0.01);
            assert!((desc.item_padding_x() - 16.0).abs() < 0.01);

            let defaults = WidgetStyleDefaults::from_resolved_theme(&resolved);
            let mut state = MenuState::new();
            state.highlighted = Some(0);
            let (out, _) = emit_menu_with_defaults(
                701,
                1,
                &desc,
                &state,
                ControlState::default(),
                Some(&defaults),
            );
            let chrome = out
                .surfaces
                .first()
                .expect("context menu must emit SurfaceChrome");
            assert!((chrome.corner_radii[0] - 14.0).abs() < 0.01);
            assert_eq!(chrome.fill_override, Some(Token::custom(12)));
            assert_eq!(chrome.border_override, Some(Token::custom(14)));
            assert_eq!(chrome.border_width_override, Some(2.0));
            assert_eq!(
                out.primitives[0].fill_token_or_uv,
                u32::from(Token::custom(13).raw())
            );
        }
    }
}
