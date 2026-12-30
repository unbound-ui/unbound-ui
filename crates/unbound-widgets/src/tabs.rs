
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy, Spring};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_icons::FluentIcon;
use unbound_input::{
    CursorKind, FocusScope, HitRegion, RovingOrientation, RovingPolicy, ScopeId, Shape,
    TabNavigationMode,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{FloatingMetrics, TabActiveStyle, TabSizingSettings, TabWidthModePreference, Token};

use crate::frame::{NavigationTransitionInfo, infer_horizontal_transition};
use crate::primitive::{glyphs_with_opacity, instance, outlined, outset_outline_radii, surface};
use crate::shell::{WidgetIcon, push_icon_badge_command, push_widget_icon_command_with_opacity};
use crate::shell_chrome_tabs::{
    SHELL_CHROME_ACTIVE_FONT_WEIGHT, SHELL_CHROME_CLOSE_GLYPH_SIZE, SHELL_CHROME_CLOSE_HIT_SIZE,
    SHELL_CHROME_CORNER_RADIUS, SHELL_CHROME_FONT_SIZE, SHELL_CHROME_INACTIVE_FONT_WEIGHT,
    SHELL_CHROME_ITEM_HEIGHT, SHELL_CHROME_LEFT_INSET,
    SHELL_CHROME_TOP_INSET, ShellChromeTabTokens, emit_shell_chrome_close_button_primitives,
    emit_shell_chrome_concave_flares, emit_shell_chrome_tab_card_surface,
    emit_shell_chrome_tab_divider, shell_chrome_attached_top_inset, shell_chrome_card_radii,
};
use crate::switch::CONTROL_LAYER;
use crate::tab_strip_actions::{
    TAB_STRIP_ACTION_BUTTON_WIDTH, TAB_STRIP_ACTION_DIVIDER_GAP, TAB_STRIP_ACTION_DIVIDER_H,
    TAB_STRIP_ACTION_DIVIDER_W, TAB_STRIP_ACTION_GAP, TabStripAction,
    TabStripActionButtonSpec, emit_tab_strip_action_button, emit_tab_strip_divider,
};
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_input::KeyName;
use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome};

pub const TAB_WIDTH: f32 = 140.0;

pub const TAB_MIN_WIDTH: f32 = 140.0;

pub const TAB_MAX_WIDTH: f32 = 240.0;

pub const TAB_STRIP_HEIGHT: f32 = 48.0;

pub const TAB_STANDARD_CORNER_RADIUS: f32 = 6.0;

pub const TAB_STANDARD_INDICATOR_HEIGHT: f32 = 3.0;

pub const TAB_STANDARD_INDICATOR_MIN_WIDTH: f32 = 16.0;

pub const TAB_STANDARD_INDICATOR_MAX_WIDTH: f32 = 24.0;

const TAB_STANDARD_INDICATOR_WIDTH_RATIO: f32 = 0.34;

pub const TAB_STANDARD_INDICATOR_RADIUS: f32 = TAB_STANDARD_INDICATOR_HEIGHT * 0.5;

const TAB_STANDARD_INDICATOR_BOTTOM_INSET: f32 = 1.0;

pub const TAB_SHELL_CORNER_RADIUS: f32 = SHELL_CHROME_CORNER_RADIUS;

pub const TAB_SHELL_ITEM_HEIGHT: f32 = SHELL_CHROME_ITEM_HEIGHT;

pub const TAB_SHELL_TOP_INSET: f32 = SHELL_CHROME_TOP_INSET;

pub const TAB_SHELL_LEFT_INSET: f32 = SHELL_CHROME_LEFT_INSET;

pub const TAB_CLOSE: f32 = SHELL_CHROME_CLOSE_GLYPH_SIZE;

pub const TAB_CLOSE_HIT_SIZE: f32 = SHELL_CHROME_CLOSE_HIT_SIZE;

pub const TAB_ADD_WIDTH: f32 = 32.0;

pub const TAB_ADD_HEIGHT: f32 = 28.0;

pub const TAB_ADD_GAP: f32 = 4.0;

pub const TAB_ADD_DROPDOWN_WIDTH: f32 = 24.0;

pub const TAB_LIST_BUTTON_WIDTH: f32 = 28.0;

pub const TAB_SCROLL_BUTTON_WIDTH: f32 = 24.0;

pub const TAB_ADD_SPLIT_DIVIDER_W: f32 = TAB_STRIP_ACTION_DIVIDER_W;

pub const TAB_ADD_SPLIT_DIVIDER_GAP: f32 = TAB_STRIP_ACTION_DIVIDER_GAP;

#[must_use]
pub const fn tab_item_node(tabs_key: u64, index: usize) -> u64 {
    tabs_key ^ 0x5441_4249_0000_0000u64 ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 1
}

#[must_use]
pub const fn tab_close_node(tabs_key: u64, index: usize) -> u64 {
    tabs_key ^ 0x5441_4243_0000_0000u64 ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 2
}

#[must_use]
pub const fn tab_add_node(tabs_key: u64) -> u64 {
    tabs_key ^ 0x5441_4241_0000_0000u64 ^ 0x5441_42FFu64
}

#[must_use]
pub const fn tab_add_dropdown_node(tabs_key: u64) -> u64 {
    tabs_key ^ 0x5441_4244_0000_0000u64 ^ 0x5441_42FEu64
}

#[must_use]
pub const fn tab_leading_action_node(tabs_key: u64, action_id: u64) -> u64 {
    tabs_key ^ 0x5441_424C_0000_0000u64 ^ action_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 3
}

#[must_use]
pub const fn tab_trailing_action_node(tabs_key: u64, action_id: u64) -> u64 {
    tabs_key ^ 0x5441_4254_0000_0000u64 ^ action_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 4
}

#[must_use]
pub const fn tab_list_dropdown_node(tabs_key: u64) -> u64 {
    unbound_input::derive_item_id(unbound_input::FocusId::new(tabs_key), 0x5441_424C_0001u64).raw()
}

#[must_use]
pub const fn tab_scroll_left_node(tabs_key: u64) -> u64 {
    unbound_input::derive_item_id(unbound_input::FocusId::new(tabs_key), 0x5441_4253_0001u64).raw()
}

#[must_use]
pub const fn tab_scroll_right_node(tabs_key: u64) -> u64 {
    unbound_input::derive_item_id(unbound_input::FocusId::new(tabs_key), 0x5441_4253_0002u64).raw()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabViewStyle {
    #[default]
    Standard,
    ShellChrome,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TabWidthMode {
    #[default]
    Fixed,
    Adaptive {
        min_width: f32,
        max_width: f32,
    },
}

impl TabWidthMode {
    #[must_use]
    pub const fn adaptive_default() -> Self {
        Self::Adaptive {
            min_width: TAB_MIN_WIDTH,
            max_width: TAB_MAX_WIDTH,
        }
    }
}

pub const TAB_TEAR_OFF_THRESHOLD: f32 = 36.0;

#[derive(Clone, Debug, PartialEq)]
pub enum TabViewEvent {
    Selected {
        id: u64,
        index: usize,
    },
    CloseRequested {
        id: u64,
        index: usize,
    },
    AddClicked,
    AddDropdownClicked {
        anchor: Rect,
    },
    TabListDropdownClicked {
        anchor: Rect,
    },
    ScrollLeftClicked,
    ScrollRightClicked,
    ActionClicked {
        id: u64,
        anchor: Rect,
    },
    ContextMenuRequested {
        id: u64,
        index: usize,
        screen_pos: [i32; 2],
    },
    Reordered {
        id: u64,
        from_index: usize,
        to_index: usize,
    },
    TearOffThresholdCrossed {
        id: u64,
        index: usize,
        pos_logical: Vec2,
    },
    TearOffRequested {
        id: u64,
        index: usize,
        screen_pos: [i32; 2],
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabDragSession {
    pub id: u64,
    pub origin_index: usize,
    pub current_index: usize,
    pub press_pos: Vec2,
    pub current_pos: Vec2,
    pub detached: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabItem {
    pub id: u64,
    pub title: String,
    pub icon: Option<FluentIcon>,
    pub widget_icon: WidgetIcon,
    pub closable: bool,
    pub pinned: bool,
    pub tooltip: Option<String>,
    pub opacity: f32,
    pub icon_badge: Option<(FluentIcon, Option<Token>)>,
    pub border_highlight: Option<Token>,
}

impl TabItem {
    #[must_use]
    pub fn new(id: u64, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            icon: None,
            widget_icon: WidgetIcon::None,
            closable: true,
            pinned: false,
            tooltip: None,
            opacity: 1.0,
            icon_badge: None,
            border_highlight: None,
        }
    }

    #[must_use]
    pub fn fixed(mut self) -> Self {
        self.closable = false;
        self
    }

    #[must_use]
    pub fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = icon;
        self
    }

    #[must_use]
    pub fn effective_icon(&self) -> WidgetIcon {
        match &self.widget_icon {
            WidgetIcon::None => match self.icon {
                Some(icon) => WidgetIcon::fluent(icon),
                None => WidgetIcon::None,
            },
            other => other.clone(),
        }
    }

    #[must_use]
    pub fn pinned(mut self) -> Self {
        self.pinned = true;
        self.closable = false;
        self
    }

    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    #[must_use]
    pub const fn with_icon_badge(mut self, badge: Option<(FluentIcon, Option<Token>)>) -> Self {
        self.icon_badge = badge;
        self
    }

    #[must_use]
    pub const fn with_border_highlight(mut self, border: Option<Token>) -> Self {
        self.border_highlight = border;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabsDesc {
    pub rect: Rect,
    pub items: Vec<TabItem>,
    pub closable: bool,
    pub addable: bool,
    pub add_dropdown: bool,
    pub tab_width: f32,
    pub style: TabViewStyle,
    pub width_mode: TabWidthMode,
    pub shell_active_border: bool,
    pub shell_detached_chrome: bool,
    pub shell_bottom_divider: bool,
    pub leading_actions: Vec<TabStripAction>,
    pub trailing_actions: Vec<TabStripAction>,
    pub show_tab_list_button: bool,
    pub show_overflow_scroll_buttons: bool,
    pub active_style: TabActiveStyle,
    pub floating_metrics: Option<FloatingMetrics>,
    pub style_patch: crate::style_patch::StylePatch,
    pub z: u16,
}

impl TabsDesc {
    #[must_use]
    pub fn new(rect: Rect, titles: &[&str]) -> Self {
        Self {
            rect,
            items: titles
                .iter()
                .enumerate()
                .map(|(index, title)| TabItem::new(index as u64 + 1, *title))
                .collect(),
            closable: true,
            addable: false,
            add_dropdown: false,
            tab_width: TAB_WIDTH,
            style: TabViewStyle::Standard,
            width_mode: TabWidthMode::Fixed,
            shell_active_border: false,
            shell_detached_chrome: false,
            shell_bottom_divider: false,
            leading_actions: Vec::new(),
            trailing_actions: Vec::new(),
            show_tab_list_button: false,
            show_overflow_scroll_buttons: false,
            active_style: TabActiveStyle::AdaptiveMonochrome,
            floating_metrics: None,
            style_patch: crate::style_patch::StylePatch::default(),
            z: 620,
        }
    }

    #[must_use]
    pub fn with_items(mut self, items: Vec<TabItem>) -> Self {
        self.items = items;
        self
    }

    #[must_use]
    pub fn with_addable(mut self, addable: bool) -> Self {
        self.addable = addable;
        self
    }

    #[must_use]
    pub fn with_add_dropdown(mut self, enabled: bool) -> Self {
        self.add_dropdown = enabled;
        self
    }

    #[must_use]
    pub fn with_tab_width(mut self, width: f32) -> Self {
        self.tab_width = width.max(24.0);
        self
    }

    #[must_use]
    pub fn with_style(mut self, style: TabViewStyle) -> Self {
        self.style = style;
        self
    }

    #[must_use]
    pub fn with_width_mode(mut self, width_mode: TabWidthMode) -> Self {
        self.width_mode = width_mode;
        self
    }

    #[must_use]
    pub fn with_tab_sizing(self, sizing: TabSizingSettings) -> Self {
        let s = sizing.sanitized();
        match s.mode {
            TabWidthModePreference::Fixed => self
                .with_width_mode(TabWidthMode::Fixed)
                .with_tab_width(s.clamped_fixed_width()),
            TabWidthModePreference::Adaptive => self.with_width_mode(TabWidthMode::Adaptive {
                min_width: s.min_width,
                max_width: s.max_width,
            }),
        }
    }

    #[must_use]
    pub fn with_shell_active_border(mut self, enabled: bool) -> Self {
        self.shell_active_border = enabled;
        self
    }

    #[must_use]
    pub fn with_shell_detached_chrome(mut self, enabled: bool) -> Self {
        self.shell_detached_chrome = enabled;
        self
    }

    #[must_use]
    pub fn with_shell_bottom_divider(mut self, enabled: bool) -> Self {
        self.shell_bottom_divider = enabled;
        self
    }

    #[must_use]
    pub fn with_leading_actions(mut self, actions: Vec<TabStripAction>) -> Self {
        self.leading_actions = actions;
        self
    }

    #[must_use]
    pub fn with_trailing_actions(mut self, actions: Vec<TabStripAction>) -> Self {
        self.trailing_actions = actions;
        self
    }

    #[must_use]
    pub fn with_show_tab_list_button(mut self, enabled: bool) -> Self {
        self.show_tab_list_button = enabled;
        self
    }

    #[must_use]
    pub fn with_overflow_scroll_buttons(mut self, enabled: bool) -> Self {
        self.show_overflow_scroll_buttons = enabled;
        self
    }

    #[must_use]
    pub const fn with_active_style(mut self, active_style: TabActiveStyle) -> Self {
        self.active_style = active_style;
        self
    }

    #[must_use]
    pub const fn with_floating_metrics(mut self, metrics: FloatingMetrics) -> Self {
        self.floating_metrics = Some(metrics);
        self
    }

    #[must_use]
    pub fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn effective_standard_corner_radius(&self) -> f32 {
        self.floating_metrics
            .map_or(TAB_STANDARD_CORNER_RADIUS, |m| m.seg_item_radius)
    }

    #[must_use]
    pub fn effective_trailing_actions(&self) -> Vec<TabStripAction> {
        if !self.trailing_actions.is_empty() {
            return self.trailing_actions.clone();
        }
        if !self.addable {
            return Vec::new();
        }
        if self.add_dropdown {
            vec![
                TabStripAction::new_tab(),
                TabStripAction::Separator,
                TabStripAction::tab_list_dropdown("New tab options"),
            ]
        } else {
            vec![TabStripAction::new_tab()]
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn tab_index_by_id(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }

    #[must_use]
    pub fn tab_anchor_node(&self, tabs_key: u64, id: u64) -> Option<u64> {
        let index = self.tab_index_by_id(id)?;
        Some(tab_item_node(tabs_key, index))
    }

    #[must_use]
    pub fn tab_anchor_rect(&self, id: u64, scroll: f32) -> Option<Rect> {
        let index = self.tab_index_by_id(id)?;
        let rect = self.tab_rect(index, scroll);
        (rect.size.x > 0.0 && rect.size.y > 0.0).then_some(rect)
    }

    #[must_use]
    pub(crate) fn shell_left_inset(&self) -> f32 {
        match self.style {
            TabViewStyle::Standard => 0.0,
            TabViewStyle::ShellChrome => {
                if self.show_tab_list_button {
                    2.0
                } else {
                    TAB_SHELL_LEFT_INSET
                }
            }
        }
    }

    #[must_use]
    fn horizontal_action_width(&self, action: &TabStripAction) -> f32 {
        match action {
            TabStripAction::NewTab { .. } => match self.style {
                TabViewStyle::Standard => TAB_STRIP_HEIGHT,
                TabViewStyle::ShellChrome => TAB_ADD_WIDTH,
            },
            TabStripAction::TabListDropdown { .. } => TAB_ADD_DROPDOWN_WIDTH,
            TabStripAction::Separator => {
                TAB_ADD_SPLIT_DIVIDER_GAP * 2.0 + TAB_ADD_SPLIT_DIVIDER_W
            }
            TabStripAction::IconButton { .. } => TAB_STRIP_ACTION_BUTTON_WIDTH,
        }
    }

    #[must_use]
    fn actions_span_width(&self, actions: &[TabStripAction]) -> f32 {
        let mut total = 0.0_f32;
        for (idx, action) in actions.iter().enumerate() {
            if idx > 0 {
                let prev_sep = matches!(actions[idx - 1], TabStripAction::Separator);
                let curr_sep = matches!(action, TabStripAction::Separator);
                if !prev_sep && !curr_sep {
                    total += TAB_STRIP_ACTION_GAP;
                }
            }
            total += self.horizontal_action_width(action);
        }
        total
    }

    #[must_use]
    pub(crate) fn leading_cluster_width(&self) -> f32 {
        if self.leading_actions.is_empty() {
            return 0.0;
        }
        self.actions_span_width(&self.leading_actions) + TAB_ADD_GAP
    }

    #[must_use]
    pub(crate) fn add_cluster_width(&self) -> f32 {
        let actions = self.effective_trailing_actions();
        if actions.is_empty() {
            return 0.0;
        }
        let span = self.actions_span_width(&actions);
        match self.style {
            TabViewStyle::Standard => span,
            TabViewStyle::ShellChrome => TAB_ADD_GAP + span,
        }
    }

    #[must_use]
    pub(crate) fn tab_list_slot_width(&self) -> f32 {
        if self.show_tab_list_button {
            TAB_LIST_BUTTON_WIDTH + TAB_ADD_GAP
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn chrome_overhead_width(&self) -> f32 {
        self.shell_left_inset()
            + self.tab_list_slot_width()
            + self.leading_cluster_width()
            + self.add_cluster_width()
    }

    #[must_use]
    pub fn ideal_width(&self) -> f32 {
        let ideal_tab_w = match self.width_mode {
            TabWidthMode::Fixed => self.tab_width.max(24.0),
            TabWidthMode::Adaptive {
                min_width,
                max_width,
            } => max_width.max(min_width.max(24.0)),
        };
        self.chrome_overhead_width() + (self.count() as f32) * ideal_tab_w
    }

    #[must_use]
    fn base_strip_width(&self) -> f32 {
        (self.rect.size.x - self.chrome_overhead_width()).max(0.0)
    }

    #[must_use]
    fn tab_width_for_avail(&self, avail_width: f32) -> f32 {
        match self.width_mode {
            TabWidthMode::Fixed => self.tab_width.max(24.0),
            TabWidthMode::Adaptive {
                min_width,
                max_width,
            } => {
                let min_w = min_width.max(24.0);
                let max_w = max_width.max(min_w);
                let count = self.count();
                if count == 0 {
                    max_w
                } else {
                    (avail_width / count as f32).clamp(min_w, max_w)
                }
            }
        }
    }

    #[must_use]
    pub fn overflow_scroll_buttons_active(&self) -> bool {
        if !self.show_overflow_scroll_buttons || self.count() == 0 {
            return false;
        }
        let base_w = self.base_strip_width();
        let scroll_reserve = (TAB_SCROLL_BUTTON_WIDTH + TAB_ADD_GAP) * 2.0;
        if base_w <= scroll_reserve + 24.0 {
            return false;
        }
        let base_tab_w = self.tab_width_for_avail(base_w);
        self.count() as f32 * base_tab_w - base_w > 0.5
    }

    #[must_use]
    fn scroll_button_slot_width(&self) -> f32 {
        if self.overflow_scroll_buttons_active() {
            TAB_SCROLL_BUTTON_WIDTH + TAB_ADD_GAP
        } else {
            0.0
        }
    }

    #[must_use]
    fn strip_left_offset(&self) -> f32 {
        self.shell_left_inset()
            + self.tab_list_slot_width()
            + self.leading_cluster_width()
            + self.scroll_button_slot_width()
    }

    #[must_use]
    pub fn strip_width(&self) -> f32 {
        (self.base_strip_width() - self.scroll_button_slot_width() * 2.0).max(0.0)
    }

    #[must_use]
    pub fn effective_tab_width(&self) -> f32 {
        self.tab_width_for_avail(self.strip_width())
    }

    #[must_use]
    pub fn scroll_step(&self) -> f32 {
        let strip = self.strip_width().max(80.0);
        (self.effective_tab_width() * 1.5).max(80.0).min(strip)
    }

    #[must_use]
    pub fn tab_list_button_rect(&self) -> Option<Rect> {
        if !self.show_tab_list_button {
            return None;
        }
        let (y, h) = self.action_vertical_band();
        Some(Rect::new(
            self.rect.origin.x + self.shell_left_inset(),
            y,
            TAB_LIST_BUTTON_WIDTH,
            h,
        ))
    }

    #[must_use]
    pub fn scroll_left_button_rect(&self) -> Option<Rect> {
        if !self.overflow_scroll_buttons_active() {
            return None;
        }
        let (y, h) = self.action_vertical_band();
        let x = self.rect.origin.x
            + self.shell_left_inset()
            + self.tab_list_slot_width()
            + self.leading_cluster_width();
        Some(Rect::new(x, y, TAB_SCROLL_BUTTON_WIDTH, h))
    }

    #[must_use]
    pub fn scroll_right_button_rect(&self) -> Option<Rect> {
        if !self.overflow_scroll_buttons_active() {
            return None;
        }
        let (y, h) = self.action_vertical_band();
        let x = self.rect.origin.x + self.strip_left_offset() + self.strip_width() + TAB_ADD_GAP;
        Some(Rect::new(x, y, TAB_SCROLL_BUTTON_WIDTH, h))
    }

    #[must_use]
    pub fn max_scroll(&self) -> f32 {
        (self.count() as f32 * self.effective_tab_width() - self.strip_width()).max(0.0)
    }

    #[must_use]
    pub fn is_overflowing(&self) -> bool {
        self.max_scroll() > 0.5
    }

    fn shell_vertical_insets(&self) -> (f32, f32) {
        match self.style {
            TabViewStyle::Standard => (0.0, 0.0),
            TabViewStyle::ShellChrome if self.shell_detached_chrome => {
                let total_inset =
                    (self.rect.size.y - TAB_SHELL_ITEM_HEIGHT).clamp(0.0, TAB_SHELL_TOP_INSET);
                let min_bottom = 2.0f32.min((self.rect.size.y - 1.0).max(0.0));
                let bottom = (total_inset * 0.5).max(min_bottom);
                let top = (total_inset - bottom).max(0.0);
                (top, bottom)
            }
            TabViewStyle::ShellChrome => {
                let top = shell_chrome_attached_top_inset(self.rect.size.y);
                (top, 0.0)
            }
        }
    }

    #[must_use]
    pub fn raw_tab_rect(&self, index: usize, scroll: f32) -> Rect {
        let w = self.effective_tab_width();
        let (top_inset, bottom_inset) = self.shell_vertical_insets();
        let left_origin = self.strip_left_offset();
        Rect::new(
            self.rect.origin.x + left_origin + index as f32 * w - scroll,
            self.rect.origin.y + top_inset,
            w,
            (self.rect.size.y - top_inset - bottom_inset).max(0.0),
        )
    }

    #[must_use]
    pub fn tab_rect(&self, index: usize, scroll: f32) -> Rect {
        let raw = self.raw_tab_rect(index, scroll);
        let (top_inset, bottom_inset) = self.shell_vertical_insets();
        let left_origin = self.strip_left_offset();
        let strip = Rect::new(
            self.rect.origin.x + left_origin,
            self.rect.origin.y + top_inset,
            self.strip_width(),
            (self.rect.size.y - top_inset - bottom_inset).max(0.0),
        );
        raw.intersect(&strip)
    }

    #[must_use]
    pub fn icon_rect(&self, index: usize, scroll: f32) -> Option<Rect> {
        let tab = self.items.get(index)?;
        if tab.effective_icon() == WidgetIcon::None {
            return None;
        }
        let visible = self.tab_rect(index, scroll);
        if visible.size.x < 36.0 || visible.size.y < 16.0 {
            return None;
        }
        Some(Rect::new(
            visible.origin.x + 12.0,
            visible.origin.y + (visible.size.y - 16.0) * 0.5,
            16.0,
            16.0,
        ))
    }

    #[must_use]
    pub fn label_rect(&self, index: usize, scroll: f32) -> Rect {
        let visible = self.tab_rect(index, scroll);
        if visible.size.x <= 0.0 {
            return Rect::ZERO;
        }
        let left_pad = if self.icon_rect(index, scroll).is_some() {
            12.0 + 16.0 + 8.0
        } else {
            12.0
        };
        let right_edge = if let Some(close) = self.close_rect(index, scroll) {
            close.origin.x - 4.0
        } else {
            visible.max().x - 8.0
        };
        let x = visible.origin.x + left_pad;
        let w = (right_edge - x).max(0.0);
        Rect::new(x, visible.origin.y, w, visible.size.y)
    }

    #[must_use]
    pub fn close_rect(&self, index: usize, scroll: f32) -> Option<Rect> {
        let tab = self.items.get(index)?;
        if !(self.closable && tab.closable) || tab.pinned {
            return None;
        }
        let visible = self.tab_rect(index, scroll);
        match self.style {
            TabViewStyle::Standard => {
                if visible.size.x < TAB_CLOSE * 2.0 {
                    return None;
                }
                Some(Rect::new(
                    visible.max().x - TAB_CLOSE - 6.0,
                    visible.origin.y + (visible.size.y - TAB_CLOSE) * 0.5,
                    TAB_CLOSE,
                    TAB_CLOSE,
                ))
            }
            TabViewStyle::ShellChrome => {
                if visible.size.x < TAB_CLOSE_HIT_SIZE + 20.0 {
                    return None;
                }
                let hit_size = TAB_CLOSE_HIT_SIZE.min(visible.size.y);
                Some(Rect::new(
                    visible.max().x - hit_size - 4.0,
                    visible.origin.y + (visible.size.y - hit_size) * 0.5,
                    hit_size,
                    hit_size,
                ))
            }
        }
    }

    #[must_use]
    fn action_vertical_band(&self) -> (f32, f32) {
        match self.style {
            TabViewStyle::Standard => (self.rect.origin.y, self.rect.size.y),
            TabViewStyle::ShellChrome => {
                let (top_inset, bottom_inset) = self.shell_vertical_insets();
                let card_h = (self.rect.size.y - top_inset - bottom_inset).max(0.0);
                let btn_h = TAB_ADD_HEIGHT.min(card_h);
                let y = self.rect.origin.y + top_inset + (card_h - btn_h) * 0.5;
                (y, btn_h)
            }
        }
    }

    #[must_use]
    pub fn leading_action_rects(&self) -> Vec<(TabStripAction, Rect)> {
        if self.leading_actions.is_empty() {
            return Vec::new();
        }
        let (y, h) = self.action_vertical_band();
        let mut cursor_x =
            self.rect.origin.x + self.shell_left_inset() + self.tab_list_slot_width();
        let mut out = Vec::with_capacity(self.leading_actions.len());
        for (idx, action) in self.leading_actions.iter().enumerate() {
            if idx > 0 {
                let prev_sep = matches!(self.leading_actions[idx - 1], TabStripAction::Separator);
                let curr_sep = matches!(action, TabStripAction::Separator);
                if !prev_sep && !curr_sep {
                    cursor_x += TAB_STRIP_ACTION_GAP;
                }
            }
            let w = self.horizontal_action_width(action);
            out.push((action.clone(), Rect::new(cursor_x, y, w, h)));
            cursor_x += w;
        }
        out
    }

    #[must_use]
    pub fn trailing_action_rects_scrolled(&self, scroll: f32) -> Vec<(TabStripAction, Rect)> {
        let actions = self.effective_trailing_actions();
        if actions.is_empty() {
            return Vec::new();
        }
        let span = self.actions_span_width(&actions);
        let (y, h) = self.action_vertical_band();
        let start_x = match self.style {
            TabViewStyle::Standard => (self.rect.max().x - span).max(self.rect.origin.x),
            TabViewStyle::ShellChrome => {
                if let Some(scroll_right) = self.scroll_right_button_rect() {
                    let min_x = scroll_right.max().x + TAB_ADD_GAP;
                    let max_x = (self.rect.max().x - span).max(min_x);
                    min_x.min(max_x)
                } else {
                    let left_origin = self.strip_left_offset();
                    let flow_x = self.rect.origin.x
                        + left_origin
                        + self.count() as f32 * self.effective_tab_width()
                        - scroll
                        + TAB_ADD_GAP;
                    let min_x = self.rect.origin.x + left_origin;
                    let max_x = (self.rect.max().x - span).max(min_x);
                    flow_x.min(max_x).max(min_x)
                }
            }
        };
        let mut cursor_x = start_x;
        let mut out = Vec::with_capacity(actions.len());
        for (idx, action) in actions.iter().enumerate() {
            if idx > 0 {
                let prev_sep = matches!(actions[idx - 1], TabStripAction::Separator);
                let curr_sep = matches!(action, TabStripAction::Separator);
                if !prev_sep && !curr_sep {
                    cursor_x += TAB_STRIP_ACTION_GAP;
                }
            }
            let w = self.horizontal_action_width(action);
            out.push((action.clone(), Rect::new(cursor_x, y, w, h)));
            cursor_x += w;
        }
        out
    }

    #[must_use]
    pub fn action_rect_scrolled(&self, action_id: u64, scroll: f32) -> Option<Rect> {
        self.leading_action_rects()
            .into_iter()
            .chain(self.trailing_action_rects_scrolled(scroll))
            .find_map(|(action, rect)| match action {
                TabStripAction::IconButton { id, .. } if id == action_id => Some(rect),
                _ => None,
            })
    }

    #[must_use]
    pub fn add_rect(&self) -> Option<Rect> {
        self.add_rect_scrolled(0.0)
    }

    #[must_use]
    pub fn add_rect_scrolled(&self, scroll: f32) -> Option<Rect> {
        self.trailing_action_rects_scrolled(scroll)
            .into_iter()
            .chain(self.leading_action_rects())
            .find_map(|(action, rect)| matches!(action, TabStripAction::NewTab { .. }).then_some(rect))
    }

    #[must_use]
    pub fn add_dropdown_rect(&self) -> Option<Rect> {
        self.add_dropdown_rect_scrolled(0.0)
    }

    #[must_use]
    pub fn add_dropdown_rect_scrolled(&self, scroll_offset: f32) -> Option<Rect> {
        self.trailing_action_rects_scrolled(scroll_offset)
            .into_iter()
            .chain(self.leading_action_rects())
            .find_map(|(action, rect)| {
                matches!(action, TabStripAction::TabListDropdown { .. }).then_some(rect)
            })
    }

    #[must_use]
    pub fn hit_test_close(&self, scroll: f32, pos: Vec2) -> Option<usize> {
        for index in 0..self.count() {
            if let Some(close) = self.close_rect(index, scroll) {
                if close.contains_point(pos) {
                    return Some(index);
                }
            }
        }
        None
    }

    #[must_use]
    pub fn hit_test_add(&self, scroll: f32, pos: Vec2) -> bool {
        self.add_rect_scrolled(scroll)
            .is_some_and(|rect| rect.contains_point(pos))
    }

    #[must_use]
    pub fn hit_test_add_dropdown(&self, scroll: f32, pos: Vec2) -> bool {
        self.add_dropdown_rect_scrolled(scroll)
            .is_some_and(|rect| rect.contains_point(pos))
    }

    #[must_use]
    pub fn hit_test_tab(&self, scroll: f32, pos: Vec2) -> Option<usize> {
        for index in 0..self.count() {
            let rect = self.tab_rect(index, scroll);
            if rect.size.x > 0.0 && rect.size.y > 0.0 && rect.contains_point(pos) {
                return Some(index);
            }
        }
        None
    }

    #[must_use]
    pub fn hit_test_non_tab_control(&self, scroll: f32, pos: Vec2) -> bool {
        self.tab_list_button_rect()
            .is_some_and(|rect| rect.contains_point(pos))
            || self
                .scroll_left_button_rect()
                .is_some_and(|rect| rect.contains_point(pos))
            || self
                .scroll_right_button_rect()
                .is_some_and(|rect| rect.contains_point(pos))
            || self.hit_test_close(scroll, pos).is_some()
            || self.hit_test_add(scroll, pos)
            || self.hit_test_add_dropdown(scroll, pos)
            || self
                .leading_action_rects()
                .into_iter()
                .chain(self.trailing_action_rects_scrolled(scroll))
                .any(|(action, anchor)| {
                    !matches!(action, TabStripAction::Separator) && anchor.contains_point(pos)
                })
    }

    #[must_use]
    pub const fn infer_transition(
        &self,
        previous_index: Option<usize>,
        next_index: usize,
    ) -> NavigationTransitionInfo {
        infer_horizontal_transition(previous_index, next_index)
    }

    #[must_use]
    pub fn infer_transition_by_id(
        &self,
        previous_id: Option<u64>,
        next_id: u64,
    ) -> NavigationTransitionInfo {
        if previous_id == Some(next_id) {
            return NavigationTransitionInfo::Suppress;
        }
        let Some(prev_id) = previous_id else {
            return NavigationTransitionInfo::Entrance;
        };
        let prev_index = self.items.iter().position(|item| item.id == prev_id);
        let next_index = self.items.iter().position(|item| item.id == next_id);
        match (prev_index, next_index) {
            (Some(prev), Some(next)) => infer_horizontal_transition(Some(prev), next),
            _ => NavigationTransitionInfo::Entrance,
        }
    }

    pub fn handle_left_click(&self, state: &mut TabsState, pos: Vec2) -> Option<TabViewEvent> {
        if let Some(anchor) = self.tab_list_button_rect()
            && anchor.contains_point(pos)
        {
            return Some(TabViewEvent::TabListDropdownClicked { anchor });
        }
        if let Some(rect) = self.scroll_left_button_rect()
            && rect.contains_point(pos)
        {
            if state.scroll_x > 0.5 {
                state.scroll_by(self, -self.scroll_step());
                return Some(TabViewEvent::ScrollLeftClicked);
            }
            return None;
        }
        if let Some(rect) = self.scroll_right_button_rect()
            && rect.contains_point(pos)
        {
            if state.scroll_x + 0.5 < self.max_scroll() {
                state.scroll_by(self, self.scroll_step());
                return Some(TabViewEvent::ScrollRightClicked);
            }
            return None;
        }
        if let Some(index) = self.hit_test_close(state.scroll_x, pos) {
            let id = self.items[index].id;
            return Some(TabViewEvent::CloseRequested { id, index });
        }
        if self.hit_test_add(state.scroll_x, pos) {
            return Some(TabViewEvent::AddClicked);
        }
        if let Some(anchor) = self.add_dropdown_rect_scrolled(state.scroll_x) {
            if anchor.contains_point(pos) {
                return Some(TabViewEvent::AddDropdownClicked { anchor });
            }
        }
        for (action, anchor) in self
            .leading_action_rects()
            .into_iter()
            .chain(self.trailing_action_rects_scrolled(state.scroll_x))
        {
            if let TabStripAction::IconButton {
                id,
                disabled: false,
                ..
            } = action
                && anchor.contains_point(pos)
            {
                return Some(TabViewEvent::ActionClicked { id, anchor });
            }
        }
        if let Some(index) = self.hit_test_tab(state.scroll_x, pos) {
            let id = self.items[index].id;
            state.activate(self, index);
            return Some(TabViewEvent::Selected { id, index });
        }
        None
    }

    #[must_use]
    pub fn handle_right_click(&self, state: &TabsState, pos: Vec2) -> Option<TabViewEvent> {
        let index = self.hit_test_tab(state.scroll_x, pos)?;
        let id = self.items[index].id;
        Some(TabViewEvent::ContextMenuRequested {
            id,
            index,
            screen_pos: [pos.x.round() as i32, pos.y.round() as i32],
        })
    }

    #[must_use]
    pub fn should_tear_off(
        &self,
        pos_logical: Vec2,
        window_bounds_logical: Option<Rect>,
        threshold: f32,
    ) -> bool {
        let t = threshold.max(8.0);
        let outside_strip = pos_logical.y < self.rect.origin.y - t
            || pos_logical.y > self.rect.max().y + t
            || pos_logical.x < self.rect.origin.x - t
            || pos_logical.x > self.rect.max().x + t;
        let outside_window =
            window_bounds_logical.is_some_and(|wb| !wb.contains_point(pos_logical));
        outside_strip || outside_window
    }

    pub fn handle_pointer_press(&self, state: &mut TabsState, pos: Vec2) -> Option<TabViewEvent> {
        if let Some(anchor) = self.tab_list_button_rect()
            && anchor.contains_point(pos)
        {
            return Some(TabViewEvent::TabListDropdownClicked { anchor });
        }
        if let Some(rect) = self.scroll_left_button_rect()
            && rect.contains_point(pos)
        {
            if state.scroll_x > 0.5 {
                state.scroll_by(self, -self.scroll_step());
                return Some(TabViewEvent::ScrollLeftClicked);
            }
            return None;
        }
        if let Some(rect) = self.scroll_right_button_rect()
            && rect.contains_point(pos)
        {
            if state.scroll_x + 0.5 < self.max_scroll() {
                state.scroll_by(self, self.scroll_step());
                return Some(TabViewEvent::ScrollRightClicked);
            }
            return None;
        }
        if let Some(index) = self.hit_test_close(state.scroll_x, pos) {
            let id = self.items[index].id;
            return Some(TabViewEvent::CloseRequested { id, index });
        }
        if self.hit_test_add(state.scroll_x, pos) {
            return Some(TabViewEvent::AddClicked);
        }
        if let Some(anchor) = self.add_dropdown_rect_scrolled(state.scroll_x) {
            if anchor.contains_point(pos) {
                return Some(TabViewEvent::AddDropdownClicked { anchor });
            }
        }
        for (action, anchor) in self
            .leading_action_rects()
            .into_iter()
            .chain(self.trailing_action_rects_scrolled(state.scroll_x))
        {
            if let TabStripAction::IconButton {
                id,
                disabled: false,
                ..
            } = action
                && anchor.contains_point(pos)
            {
                return Some(TabViewEvent::ActionClicked { id, anchor });
            }
        }
        if let Some(index) = self.hit_test_tab(state.scroll_x, pos) {
            let id = self.items[index].id;
            state.activate(self, index);
            state.dragging = Some(TabDragSession {
                id,
                origin_index: index,
                current_index: index,
                press_pos: pos,
                current_pos: pos,
                detached: false,
            });
            return Some(TabViewEvent::Selected { id, index });
        }
        None
    }

    pub fn handle_pointer_move(
        &self,
        state: &mut TabsState,
        pos: Vec2,
        window_bounds_logical: Option<Rect>,
    ) -> Option<TabViewEvent> {
        let mut session = state.dragging?;
        let was_detached = session.detached;
        session.current_pos = pos;
        let now_detached =
            self.should_tear_off(pos, window_bounds_logical, state.tear_off_threshold);
        session.detached = now_detached;
        if now_detached && !was_detached {
            state.dragging = Some(session);
            return Some(TabViewEvent::TearOffThresholdCrossed {
                id: session.id,
                index: session.current_index,
                pos_logical: pos,
            });
        }
        if !now_detached && (pos.x - session.press_pos.x).abs() > 4.0 && self.count() > 1 {
            let tab_w = self.effective_tab_width().max(1.0);
            let rel_x = (pos.x - (self.rect.origin.x + self.strip_left_offset()) + state.scroll_x)
                .max(0.0);
            let target = (rel_x / tab_w).floor() as usize;
            let clamped = target.min(self.count() - 1);
            if clamped != session.current_index {
                let from_index = session.current_index;
                session.current_index = clamped;
                state.active = clamped;
                state.dragging = Some(session);
                return Some(TabViewEvent::Reordered {
                    id: session.id,
                    from_index,
                    to_index: clamped,
                });
            }
        }
        state.dragging = Some(session);
        None
    }

    pub fn handle_pointer_release(
        &self,
        state: &mut TabsState,
        pos_logical: Vec2,
        window_origin_physical: (i32, i32),
        window_size_physical: Option<(u32, u32)>,
        scale_factor: f32,
    ) -> Option<TabViewEvent> {
        let session = state.dragging.take()?;
        let scale = scale_factor.max(0.5);
        let window_bounds_logical = window_size_physical
            .map(|(w, h)| Rect::new(0.0, 0.0, w as f32 / scale, h as f32 / scale));
        let tear_off = session.detached
            || self.should_tear_off(pos_logical, window_bounds_logical, state.tear_off_threshold);
        if tear_off {
            let screen_x = window_origin_physical.0 + (pos_logical.x * scale).round() as i32;
            let screen_y = window_origin_physical.1 + (pos_logical.y * scale).round() as i32;
            return Some(TabViewEvent::TearOffRequested {
                id: session.id,
                index: session.current_index,
                screen_pos: [screen_x, screen_y],
            });
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabsState {
    pub active: usize,
    pub indicator_x: Spring,
    pub indicator_w: Spring,
    pub scroll_x: f32,
    pub dragging: Option<TabDragSession>,
    pub tear_off_threshold: f32,
    pub reorder_motion: crate::tab_reorder_motion::TabReorderMotionState,
    motion_policy: MotionPolicy,
    initialised: bool,
}

impl Default for TabsState {
    fn default() -> Self {
        Self::new(0)
    }
}

impl TabsState {
    #[must_use]
    pub fn new(active: usize) -> Self {
        let mut indicator_x = Spring::new(unbound_anim::SpringPreset::Precise, 0.0);
        let mut indicator_w = Spring::new(unbound_anim::SpringPreset::Precise, 0.0);
        indicator_x.rest_threshold = 0.05;
        indicator_x.rest_velocity = 0.5;
        indicator_w.rest_threshold = 0.05;
        indicator_w.rest_velocity = 0.5;
        Self {
            active,
            indicator_x,
            indicator_w,
            scroll_x: 0.0,
            dragging: None,
            tear_off_threshold: TAB_TEAR_OFF_THRESHOLD,
            reorder_motion: crate::tab_reorder_motion::TabReorderMotionState::new(),
            motion_policy: MotionPolicy::normal(),
            initialised: false,
        }
    }

    #[must_use]
    pub fn tab_visual_offset_x(&self, desc: &TabsDesc, index: usize) -> f32 {
        desc.items
            .get(index)
            .map_or(0.0, |item| self.reorder_motion.offset_for(item.id))
    }

    fn sync_reorder_motion(&mut self, desc: &TabsDesc, policy: MotionPolicy) {
        let slots: Vec<(u64, f32)> = desc
            .items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let local_x = desc.tab_rect(idx, 0.0).origin.x - desc.rect.origin.x;
                (item.id, local_x)
            })
            .collect();
        let dragged_id = self.dragging.map(|d| d.id);
        self.reorder_motion.sync_layout(&slots, dragged_id, policy);
    }

    pub fn handle_command(
        &mut self,
        id: &unbound_input::CommandId,
        tab_ids: &[u64],
    ) -> Option<TabViewEvent> {
        if tab_ids.is_empty() {
            return None;
        }
        let len = tab_ids.len();
        match id.as_str() {
            unbound_input::commands::builtin_commands::TAB_NEXT => {
                self.active = (self.active + 1) % len;
                Some(TabViewEvent::Selected {
                    id: tab_ids[self.active],
                    index: self.active,
                })
            }
            unbound_input::commands::builtin_commands::TAB_PREV => {
                self.active = if self.active == 0 {
                    len - 1
                } else {
                    self.active - 1
                };
                Some(TabViewEvent::Selected {
                    id: tab_ids[self.active],
                    index: self.active,
                })
            }
            unbound_input::commands::builtin_commands::TAB_CLOSE => {
                let idx = self.active.min(len - 1);
                Some(TabViewEvent::CloseRequested {
                    id: tab_ids[idx],
                    index: idx,
                })
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn active_index(&self, desc: &TabsDesc) -> usize {
        self.active.min(desc.count().saturating_sub(1))
    }

    #[must_use]
    pub fn indicator_target(&self, desc: &TabsDesc) -> (f32, f32) {
        let index = self.active_index(desc);
        let rect = desc.tab_rect(index, self.scroll_x);
        if rect.size.x <= 0.0 {
            return (rect.origin.x, 0.0);
        }
        let pill_w = (rect.size.x * TAB_STANDARD_INDICATOR_WIDTH_RATIO)
            .clamp(
                TAB_STANDARD_INDICATOR_MIN_WIDTH,
                TAB_STANDARD_INDICATOR_MAX_WIDTH,
            )
            .min(rect.size.x);
        let pill_x = rect.origin.x + (rect.size.x - pill_w) * 0.5;
        (pill_x, pill_w)
    }

    pub fn snap(&mut self, desc: &TabsDesc) {
        let (x, width) = self.indicator_target(desc);
        self.indicator_x.snap_to(x);
        self.indicator_w.snap_to(width);
        self.sync_reorder_motion(desc, MotionPolicy::reduced());
        self.reorder_motion.snap_all();
        self.initialised = true;
    }

    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
        if self
            .motion_policy
            .should_snap_for(MotionCategory::Movement, false)
        {
            let target_x = self.indicator_x.target;
            let target_w = self.indicator_w.target;
            self.indicator_x.snap_to(target_x);
            self.indicator_w.snap_to(target_w);
            self.reorder_motion.snap_all();
        }
    }

    pub fn sync(&mut self, desc: &TabsDesc) {
        if !self.initialised
            || self
                .motion_policy
                .should_snap_for(MotionCategory::Movement, false)
        {
            self.snap(desc);
            return;
        }
        let (x, width) = self.indicator_target(desc);
        self.indicator_x.set_target(x);
        self.indicator_w.set_target(width);
        self.sync_reorder_motion(desc, self.motion_policy);
    }

    pub fn advance(&mut self, dt: f32) -> bool {
        self.advance_with_policy(dt, self.motion_policy)
    }

    pub fn advance_with_policy(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        let moving_x = self
            .indicator_x
            .step_with_category(dt, policy, MotionCategory::Movement);
        let moving_w = self
            .indicator_w
            .step_with_category(dt, policy, MotionCategory::Movement);
        let moving_reorder = self.reorder_motion.step(dt, policy);
        moving_x || moving_w || moving_reorder
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.indicator_x.is_settled()
            || !self.indicator_w.is_settled()
            || self.reorder_motion.is_animating()
    }

    #[must_use]
    pub fn indicator_rect(&self, desc: &TabsDesc) -> Rect {
        Rect::new(
            self.indicator_x.value,
            desc.rect.max().y
                - TAB_STANDARD_INDICATOR_BOTTOM_INSET
                - TAB_STANDARD_INDICATOR_HEIGHT,
            self.indicator_w.value.max(0.0),
            TAB_STANDARD_INDICATOR_HEIGHT,
        )
    }

    pub fn activate(&mut self, desc: &TabsDesc, index: usize) -> bool {
        if index >= desc.count() || index == self.active_index(desc) {
            return false;
        }
        self.active = index;
        self.reveal(desc, index);
        true
    }

    pub fn reveal(&mut self, desc: &TabsDesc, index: usize) {
        let tab_w = desc.effective_tab_width();
        let left = index as f32 * tab_w;
        let right = left + tab_w;
        let width = desc.strip_width();
        if left < self.scroll_x {
            self.scroll_x = left;
        } else if right > self.scroll_x + width {
            self.scroll_x = right - width;
        }
        self.scroll_x = self.scroll_x.clamp(0.0, desc.max_scroll());
    }

    pub fn scroll_by(&mut self, desc: &TabsDesc, delta: f32) -> bool {
        let next = (self.scroll_x + delta).clamp(0.0, desc.max_scroll());
        let changed = (next - self.scroll_x).abs() > 1e-4;
        self.scroll_x = next;
        changed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabsKey {
    Left,
    Right,
    Home,
    End,
}

#[must_use]
pub fn reduce_tabs_key(desc: &TabsDesc, active: usize, key: TabsKey) -> usize {
    let count = desc.count();
    if count == 0 {
        return 0;
    }
    match key {
        TabsKey::Left => (active + count - 1) % count,
        TabsKey::Right => (active + 1) % count,
        TabsKey::Home => 0,
        TabsKey::End => count - 1,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabsTokens {
    pub strip: Token,
    pub border: Token,
    pub tab: Token,
    pub tab_hover: Token,
    pub tab_active: Token,
    pub tab_active_border: Token,
    pub tab_text: Token,
    pub tab_text_active: Token,
    pub indicator: Token,
    pub close: Token,
    pub close_hover: Token,
    pub focus_ring: Token,
}

impl TabsTokens {
    #[must_use]
    pub fn from_tab_active_style(active_style: TabActiveStyle) -> Self {
        let active = active_style.tokens();
        Self {
            strip: Token::NONE,
            border: Token::CARD_BORDER,
            tab: Token::NONE,
            tab_hover: Token::NAV_HOVER,
            tab_active: active.fill_token,
            tab_active_border: active.border_token,
            tab_text: Token::TEXT_SECONDARY,
            tab_text_active: active.text_token,
            indicator: Token::NONE,
            close: Token::TEXT_PRIMARY,
            close_hover: Token::TEXT_PRIMARY,
            focus_ring: Token::FOCUS_RING,
        }
    }

    #[must_use]
    pub fn standard() -> Self {
        Self::from_tab_active_style(TabActiveStyle::AdaptiveMonochrome)
    }

    #[must_use]
    pub fn shell_chrome() -> Self {
        let shared = ShellChromeTabTokens::attached();
        Self {
            tab: shared.inactive_fill,
            tab_hover: shared.hover_fill,
            tab_active: shared.active_fill,
            tab_active_border: Token::NONE,
            tab_text: shared.text_inactive,
            tab_text_active: shared.text_active,
            close: shared.close_fg,
            close_hover: shared.close_fg,
            ..Self::standard()
        }
    }

    #[must_use]
    pub fn shell_chrome_detached() -> Self {
        let shared = ShellChromeTabTokens::detached();
        Self {
            tab_active: shared.active_fill,
            ..Self::shell_chrome()
        }
    }

    #[must_use]
    pub fn for_desc(desc: &TabsDesc) -> Self {
        match desc.style {
            TabViewStyle::Standard => Self::from_tab_active_style(desc.active_style),
            TabViewStyle::ShellChrome if desc.shell_detached_chrome => {
                Self::shell_chrome_detached()
            }
            TabViewStyle::ShellChrome => Self::shell_chrome(),
        }
    }
}

#[must_use]
pub fn emit_tabs_strip(desc: &TabsDesc, state: &TabsState, tokens: TabsTokens) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3);
    match desc.style {
        TabViewStyle::Standard => {
            primitives.push(surface(desc.rect, 0.0, tokens.strip, desc.z));
            let line = Rect::new(
                desc.rect.origin.x,
                desc.rect.max().y - 1.0,
                desc.rect.size.x,
                1.0,
            );
            let mut bottom_line = instance(
                line,
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            bottom_line.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, 0.0);
            primitives.push(bottom_line);
            if desc.count() > 0 {
                let mut indicator = surface(
                    state.indicator_rect(desc),
                    TAB_STANDARD_INDICATOR_RADIUS,
                    tokens.indicator,
                    desc.z.saturating_add(1),
                );
                let indicator_opacity = if tokens.indicator == Token::NONE {
                    0.0
                } else {
                    1.0
                };
                indicator.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(indicator.depth_u16(), indicator_opacity);
                primitives.push(indicator);
            }
        }
        TabViewStyle::ShellChrome => {
            primitives.push(surface(desc.rect, 0.0, Token::NONE, desc.z));
            let y = desc.rect.max().y - 1.0;
            let flare_r = TAB_SHELL_CORNER_RADIUS;
            let (left_w, right_x, right_w) = if desc.shell_detached_chrome || desc.count() == 0 {
                (desc.rect.size.x, desc.rect.max().x, 0.0)
            } else {
                let active_r = desc.tab_rect(state.active_index(desc), state.scroll_x);
                let left_w = (active_r.origin.x - flare_r - desc.rect.origin.x).max(0.0);
                let right_x = (active_r.max().x + flare_r).min(desc.rect.max().x);
                let right_w = (desc.rect.max().x - right_x).max(0.0);
                (left_w, right_x, right_w)
            };
            let left_opacity = if desc.shell_bottom_divider && left_w > 0.0 {
                1.0
            } else {
                0.0
            };
            let mut left_line = instance(
                Rect::new(desc.rect.origin.x, y, left_w, 1.0),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            left_line.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, left_opacity);
            primitives.push(left_line);

            let right_opacity = if desc.shell_bottom_divider && right_w > 0.0 {
                1.0
            } else {
                0.0
            };
            let mut right_line = instance(
                Rect::new(right_x, y, right_w, 1.0),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            right_line.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, right_opacity);
            primitives.push(right_line);
        }
    }
    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit: None,
        a11y: Some(A11yNode::new(Role::TabList, "Tabs", desc.rect).with_size_of_set(desc.count())),
        focusable: false,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_tab(
    desc: &TabsDesc,
    state: &TabsState,
    index: usize,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: TabsTokens,
) -> WidgetOutput {
    let Some(item) = desc.items.get(index) else {
        return WidgetOutput::default();
    };
    let dx = state.tab_visual_offset_x(desc, index);
    let mut rect = desc.tab_rect(index, state.scroll_x);
    if rect.size.x <= 0.0 {
        return WidgetOutput::default();
    }
    rect.origin.x += dx;
    let active = index == state.active_index(desc);
    let disabled = control.disabled;
    let mut primitives = Vec::with_capacity(8 + label.len());
    let mut payloads = Vec::with_capacity(label.len());

    let text_token = if disabled {
        Token::TEXT_DISABLED
    } else if active {
        tokens.tab_text_active
    } else {
        tokens.tab_text
    };

    let hit_radii = match desc.style {
        TabViewStyle::Standard => {
            let radius = desc.effective_standard_corner_radius();
            let fill = if active {
                tokens.tab_active
            } else if matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed) {
                tokens.tab_hover
            } else {
                tokens.tab
            };
            let (border_token, border_width) =
                if active && !disabled && tokens.tab_active_border != Token::NONE {
                    (tokens.tab_active_border, 1.0)
                } else {
                    (Token::NONE, 0.0)
                };
            primitives.push(outlined(
                rect,
                radius,
                fill,
                border_token,
                border_width,
                0.0,
                desc.z,
            ));
            [radius; 4]
        }
        TabViewStyle::ShellChrome => {
            let detached = desc.shell_detached_chrome;
            let radii = shell_chrome_card_radii(active, detached);
            let active_fill = if detached && tokens.tab_active == Token::CHROME_SURFACE {
                Token::SURFACE_RAISED
            } else {
                tokens.tab_active
            };
            let shared_tokens = ShellChromeTabTokens {
                active_fill,
                inactive_fill: tokens.tab,
                hover_fill: tokens.tab_hover,
                ..ShellChromeTabTokens::attached()
            };
            primitives.push(emit_shell_chrome_tab_card_surface(
                rect,
                active,
                detached,
                control.phase,
                shared_tokens,
                Token::NONE,
                0.0,
                desc.z,
                1.0,
            ));
            let border_opacity = if active && desc.shell_active_border {
                1.0
            } else {
                0.0
            };
            let top_inset = TAB_SHELL_CORNER_RADIUS.min(rect.size.x * 0.5);
            let mut top_border = instance(
                Rect::new(
                    rect.origin.x + top_inset * 0.5,
                    rect.origin.y,
                    (rect.size.x - top_inset).max(0.0),
                    1.0,
                ),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            top_border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, border_opacity);
            primitives.push(top_border);

            let side_h = (rect.size.y - top_inset * 0.5).max(0.0);
            let mut left_border = instance(
                Rect::new(rect.origin.x, rect.origin.y + top_inset * 0.5, 1.0, side_h),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            left_border.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(desc.z, border_opacity);
            primitives.push(left_border);

            let mut right_border = instance(
                Rect::new(
                    (rect.max().x - 1.0).max(rect.origin.x),
                    rect.origin.y + top_inset * 0.5,
                    1.0,
                    side_h,
                ),
                [0.0; 4],
                tokens.border,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Background,
                desc.z,
            );
            right_border.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(desc.z, border_opacity);
            primitives.push(right_border);

            let active_idx = state.active_index(desc);
            let next_dx = state.tab_visual_offset_x(desc, index + 1);
            let show_divider = !active
                && control.phase == PointerPhase::Idle
                && index + 1 < desc.count()
                && index + 1 != active_idx
                && dx.abs() < 0.5
                && next_dx.abs() < 0.5;
            primitives.push(emit_shell_chrome_tab_divider(
                rect,
                show_divider,
                shared_tokens.divider,
                desc.z,
                1.0,
            ));

            primitives.extend(emit_shell_chrome_concave_flares(
                rect,
                active && !detached,
                active_fill,
                desc.z,
                1.0,
            ));

            radii
        }
    };

    let (highlight_token, highlight_opacity) = match item.border_highlight {
        Some(highlight) => (highlight, 1.0),
        None => (Token::NONE, 0.0),
    };
    let outline_idx = primitives.len();
    primitives.push(outset_outline_radii(
        rect,
        hit_radii,
        highlight_token,
        1.5,
        0.0,
        highlight_opacity,
        desc.z.saturating_add(1),
    ));
    let outset_outlines = vec![crate::OutsetOutlineSpec::with_radii(
        outline_idx,
        rect,
        hit_radii,
        crate::OutlineWidthRole::LightFocus,
    )];

    let mut icons = Vec::new();
    let item_opacity = item.opacity.clamp(0.0, 1.0);
    let effective_icon = item.effective_icon();
    if let Some(mut icon_r) = desc.icon_rect(index, state.scroll_x) {
        icon_r.origin.x += dx;
        push_widget_icon_command_with_opacity(
            &effective_icon,
            icon_r,
            16.0,
            text_token,
            item_opacity,
            disabled,
            desc.z,
            &mut icons,
        );
        if effective_icon != WidgetIcon::None {
            push_icon_badge_command(
                item.icon_badge,
                icon_r,
                text_token,
                disabled,
                desc.z,
                &mut icons,
            );
        }
    }

    glyphs_with_opacity(
        label,
        text_token,
        item_opacity,
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible).then(|| crate::FocusVisualSpec::standard(rect, 1.0));

    let hit = (!disabled).then(|| {
        HitRegion::new(item.id, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: hit_radii,
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let tab_label = if item.title.trim().is_empty() {
        format!("Tab {}", index + 1)
    } else {
        item.title.clone()
    };
    let mut a11y = A11yNode::new(Role::Tab, tab_label, rect)
        .clickable()
        .disabled(disabled)
        .with_position_in_set(index + 1, desc.count());
    a11y.selected = active;

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        outset_outlines,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_tab_close(
    node: u64,
    desc: &TabsDesc,
    state: &TabsState,
    index: usize,
    control: ControlState,
    tokens: TabsTokens,
) -> WidgetOutput {
    let Some(mut rect) = desc.close_rect(index, state.scroll_x) else {
        return WidgetOutput::default();
    };
    rect.origin.x += state.tab_visual_offset_x(desc, index);
    let disabled = control.disabled;
    let color = if disabled {
        Token::TEXT_DISABLED
    } else if control.phase == PointerPhase::Hovered {
        tokens.close_hover
    } else {
        tokens.close
    };
    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::with_capacity(2);
    let close_z = desc.z.saturating_add(1);
    emit_shell_chrome_close_button_primitives(
        rect,
        control.phase,
        disabled,
        color,
        close_z,
        1.0,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible).then(|| crate::FocusVisualSpec::standard(rect, 3.0));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(close_z), rect)
            .with_shape(Shape::Rounded {
                radii: [4.0; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let title = desc
        .items
        .get(index)
        .map(|item| format!("Close {}", item.title))
        .unwrap_or_else(|| crate::BuiltinWidgetLabels::current().close.to_owned());
    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(
            A11yNode::new(Role::Button, title, rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[must_use]
fn emit_tabs_add_scrolled(
    node: u64,
    desc: &TabsDesc,
    scroll: f32,
    control: ControlState,
    tokens: TabsTokens,
) -> WidgetOutput {
    let Some(rect) = desc.add_rect_scrolled(scroll) else {
        return WidgetOutput::default();
    };
    let icon = WidgetIcon::fluent(FluentIcon::Plus);
    emit_tab_strip_action_button(&TabStripActionButtonSpec {
        node,
        rect,
        icon: &icon,
        icon_size: 12.0,
        accessible_name: "New tab",
        control,
        toggled: false,
        z: desc.z,
        hit_layer: CONTROL_LAYER,
        opacity: 1.0,
        motion_slot: 0,
        trigger_node: Some(node),
        icon_color: Some(tokens.tab_text),
    })
}

#[must_use]
pub fn emit_tabs_add(
    node: u64,
    desc: &TabsDesc,
    control: ControlState,
    tokens: TabsTokens,
) -> WidgetOutput {
    emit_tabs_add_scrolled(node, desc, 0.0, control, tokens)
}

#[must_use]
pub fn emit_tabs_add_dropdown(
    node: u64,
    desc: &TabsDesc,
    scroll: f32,
    control: ControlState,
    tokens: TabsTokens,
) -> WidgetOutput {
    let Some(rect) = desc.add_dropdown_rect_scrolled(scroll) else {
        return WidgetOutput::default();
    };
    let div_h = TAB_STRIP_ACTION_DIVIDER_H.min(rect.size.y);
    let div_rect = Rect::new(
        rect.origin.x - TAB_ADD_SPLIT_DIVIDER_GAP - TAB_ADD_SPLIT_DIVIDER_W,
        rect.origin.y + (rect.size.y - div_h) * 0.5,
        TAB_ADD_SPLIT_DIVIDER_W,
        div_h,
    );
    let div_prim = emit_tab_strip_divider(div_rect, desc.z, 1.0);

    let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
    let mut btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
        node,
        rect,
        icon: &icon,
        icon_size: 12.0,
        accessible_name: "New tab options",
        control,
        toggled: false,
        z: desc.z,
        hit_layer: CONTROL_LAYER,
        opacity: 1.0,
        motion_slot: 1,
        trigger_node: Some(node),
        icon_color: Some(tokens.tab_text),
    });
    btn_out.primitives.insert(0, div_prim);
    btn_out
}

#[expect(clippy::too_many_arguments)]
fn emit_horizontal_tab_strip_action(
    tabs_node: u64,
    is_leading: bool,
    action: &TabStripAction,
    rect: Rect,
    z: u16,
    tokens: TabsTokens,
    motion_slot: u16,
    resolve_action_control: &mut impl FnMut(u64) -> ControlState,
    out: &mut WidgetOutput,
) {
    let base_z = u32::from(z);
    match action {
        TabStripAction::Separator => {
            let div_h = TAB_STRIP_ACTION_DIVIDER_H.min(rect.size.y);
            let div_rect = Rect::new(
                rect.origin.x + TAB_ADD_SPLIT_DIVIDER_GAP,
                rect.origin.y + (rect.size.y - div_h) * 0.5,
                TAB_ADD_SPLIT_DIVIDER_W,
                div_h,
            );
            out.primitives.push(emit_tab_strip_divider(div_rect, z, 1.0));
        }
        TabStripAction::NewTab { .. } => {
            let key = tab_add_node(tabs_node);
            let ctrl = resolve_action_control(key);
            let icon = WidgetIcon::fluent(FluentIcon::Plus);
            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: key,
                rect,
                icon: &icon,
                icon_size: 12.0,
                accessible_name: "New tab",
                control: ctrl,
                toggled: false,
                z,
                hit_layer: CONTROL_LAYER,
                opacity: 1.0,
                motion_slot,
                trigger_node: Some(key),
                icon_color: Some(tokens.tab_text),
            });
            if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
                hit.z = base_z;
                out.with_sub_control(key, hit, a11y, false);
                if btn_out.focusable {
                    out.push_focus_node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                }
            }
            out.append_child_primitives(btn_out);
        }
        TabStripAction::TabListDropdown { accessible_name } => {
            let key = tab_add_dropdown_node(tabs_node);
            let ctrl = resolve_action_control(key);
            let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
            let label = if accessible_name.is_empty() {
                "New tab options"
            } else {
                accessible_name.as_str()
            };
            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: key,
                rect,
                icon: &icon,
                icon_size: 12.0,
                accessible_name: label,
                control: ctrl,
                toggled: false,
                z,
                hit_layer: CONTROL_LAYER,
                opacity: 1.0,
                motion_slot,
                trigger_node: Some(key),
                icon_color: Some(tokens.tab_text),
            });
            if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
                hit.z = base_z;
                out.with_sub_control(key, hit, a11y, false);
                if btn_out.focusable {
                    out.push_focus_node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                }
            }
            out.append_child_primitives(btn_out);
        }
        TabStripAction::IconButton {
            id,
            icon,
            accessible_name,
            toggled,
            disabled,
            ..
        } => {
            let key = if is_leading {
                tab_leading_action_node(tabs_node, *id)
            } else {
                tab_trailing_action_node(tabs_node, *id)
            };
            let mut ctrl = resolve_action_control(key);
            if *disabled {
                ctrl.disabled = true;
            }
            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: key,
                rect,
                icon,
                icon_size: 14.0,
                accessible_name: accessible_name.as_str(),
                control: ctrl,
                toggled: *toggled,
                z,
                hit_layer: CONTROL_LAYER,
                opacity: 1.0,
                motion_slot,
                trigger_node: Some(key),
                icon_color: Some(tokens.tab_text),
            });
            if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
                hit.z = base_z;
                out.with_sub_control(key, hit, a11y, false);
                if btn_out.focusable {
                    out.push_focus_node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                }
            }
            out.append_child_primitives(btn_out);
        }
    }
}

#[must_use]
pub const fn tabs_focus_scope(node: u64) -> FocusScope {
    FocusScope::new(ScopeId::from_raw(node))
        .with_navigation(TabNavigationMode::Once)
        .with_roving(
            RovingPolicy::linear(RovingOrientation::Horizontal, true)
                .with_activation(unbound_input::RovingActivation::ManualActivate),
        )
}

#[must_use]
pub fn emit_tabs_with_action_control_states(
    node: u64,
    desc: &TabsDesc,
    state: &TabsState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    mut resolve_tab_control: impl FnMut(usize) -> ControlState,
    mut resolve_close_control: impl FnMut(usize) -> ControlState,
    mut resolve_action_control: impl FnMut(u64) -> ControlState,
) -> WidgetOutput {
    let mut st = state.clone();
    if !st.initialised {
        st.snap(desc);
    }
    let tokens = TabsTokens::for_desc(desc);
    let mut out = emit_tabs_strip(desc, &st, tokens);
    if desc.count() > 0 {
        let active_key = tab_item_node(node, st.active_index(desc));
        if let Some(strip_a11y) = out.a11y.as_mut() {
            strip_a11y.active_descendant = Some(active_key);
        }
    }
    out.begin_focus_scope(
        tabs_focus_scope(node)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::TAB_VIEW),
    );

    let active_idx = st.active_index(desc);
    let base_z = u32::from(desc.z);
    let close_hit_z = base_z.saturating_add(1);
    let mut shell_content_right = desc.rect.origin.x;
    let mut next_motion_slot = 0u16;

    if let Some(list_r) = desc.tab_list_button_rect() {
        shell_content_right = shell_content_right.max(list_r.max().x);
        let key = tab_list_dropdown_node(node);
        let ctrl = resolve_action_control(key);
        let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
            node: key,
            rect: list_r,
            icon: &icon,
            icon_size: 12.0,
            accessible_name: "Search tabs",
            control: ctrl,
            toggled: false,
            z: desc.z,
            hit_layer: CONTROL_LAYER,
            opacity: 1.0,
            motion_slot: next_motion_slot,
            trigger_node: Some(key),
            icon_color: Some(tokens.tab_text),
        });
        if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
            hit.z = base_z;
            out.with_sub_control(key, hit, a11y, false);
            if btn_out.focusable {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                        .with_activation(unbound_input::ActivationPolicy::Button),
                );
            }
        } else if let Some(a11y) = btn_out.a11y.clone() {
            out.sub_a11y.push((key, a11y));
        }
        out.append_child_primitives(btn_out);
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    for (action, action_r) in desc.leading_action_rects() {
        shell_content_right = shell_content_right.max(action_r.max().x);
        emit_horizontal_tab_strip_action(
            node,
            true,
            &action,
            action_r,
            desc.z,
            tokens,
            next_motion_slot,
            &mut resolve_action_control,
            &mut out,
        );
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    if let Some(scroll_l) = desc.scroll_left_button_rect() {
        shell_content_right = shell_content_right.max(scroll_l.max().x);
        let key = tab_scroll_left_node(node);
        let mut ctrl = resolve_action_control(key);
        let can_left = st.scroll_x > 0.5;
        if !can_left {
            ctrl.disabled = true;
        }
        let icon = WidgetIcon::fluent(FluentIcon::ChevronLeft);
        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
            node: key,
            rect: scroll_l,
            icon: &icon,
            icon_size: 12.0,
            accessible_name: "Scroll tabs left",
            control: ctrl,
            toggled: false,
            z: desc.z,
            hit_layer: CONTROL_LAYER,
            opacity: 1.0,
            motion_slot: next_motion_slot,
            trigger_node: Some(key),
            icon_color: Some(tokens.tab_text),
        });
        if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
            hit.z = base_z;
            out.with_sub_control(key, hit, a11y, false);
            if btn_out.focusable {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                        .with_activation(unbound_input::ActivationPolicy::Button),
                );
            }
        } else if let Some(a11y) = btn_out.a11y.clone() {
            out.sub_a11y.push((key, a11y));
        }
        out.append_child_primitives(btn_out);
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    for idx in 0..desc.count() {
        let tab_r = desc.tab_rect(idx, st.scroll_x);
        if tab_r.width() <= 0.0 {
            continue;
        }
        shell_content_right = shell_content_right.max(tab_r.max().x);
        let dx = st.tab_visual_offset_x(desc, idx);
        let mut label_r = desc.label_rect(idx, st.scroll_x);
        label_r.origin.x += dx;
        let has_icon = desc.icon_rect(idx, st.scroll_x).is_some();
        let has_close = desc.close_rect(idx, st.scroll_x).is_some();
        let align_x = match desc.style {
            TabViewStyle::Standard if !has_icon && !has_close => crate::ergonomics::AlignX::Center,
            TabViewStyle::Standard | TabViewStyle::ShellChrome => crate::ergonomics::AlignX::Left,
        };
        let title = &desc.items[idx].title;
        let glyphs = if label_r.width() > 0.0 {
            text_ctx.shape_line_ellipsized(
                title,
                label_r,
                SHELL_CHROME_FONT_SIZE,
                if idx == active_idx {
                    SHELL_CHROME_ACTIVE_FONT_WEIGHT
                } else {
                    SHELL_CHROME_INACTIVE_FONT_WEIGHT
                },
                align_x,
                crate::ergonomics::AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        let item_key = tab_item_node(node, idx);
        let tab_ctrl = resolve_tab_control(idx);
        let tab_out = emit_tab(desc, &st, idx, tab_ctrl, &glyphs, tokens);
        if let (Some(mut hit), Some(a11y)) = (tab_out.hit.clone(), tab_out.a11y.clone()) {
            hit.node = item_key;
            hit.z = base_z;
            out.with_sub_control(item_key, hit, a11y, false);
            if tab_out.focusable {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(item_key))
                        .with_activation(unbound_input::ActivationPolicy::Button)
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
                );
            }
        }
        out.append_child_primitives(tab_out);

        if desc.close_rect(idx, st.scroll_x).is_some() {
            let close_key = tab_close_node(node, idx);
            let close_ctrl = resolve_close_control(idx);
            let close_out = emit_tab_close(close_key, desc, &st, idx, close_ctrl, tokens);
            if let (Some(mut close_hit), Some(close_a11y)) =
                (close_out.hit.clone(), close_out.a11y.clone())
            {
                close_hit.z = close_hit_z;
                out.with_sub_control(close_key, close_hit, close_a11y, false);
                if close_out.focusable {
                    out.push_focus_node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(close_key))
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                }
            }
            out.append_child_primitives(close_out);
        }
    }

    if let Some(scroll_r) = desc.scroll_right_button_rect() {
        shell_content_right = shell_content_right.max(scroll_r.max().x);
        let key = tab_scroll_right_node(node);
        let mut ctrl = resolve_action_control(key);
        let can_right = st.scroll_x + 0.5 < desc.max_scroll();
        if !can_right {
            ctrl.disabled = true;
        }
        let icon = WidgetIcon::fluent(FluentIcon::ChevronRight);
        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
            node: key,
            rect: scroll_r,
            icon: &icon,
            icon_size: 12.0,
            accessible_name: "Scroll tabs right",
            control: ctrl,
            toggled: false,
            z: desc.z,
            hit_layer: CONTROL_LAYER,
            opacity: 1.0,
            motion_slot: next_motion_slot,
            trigger_node: Some(key),
            icon_color: Some(tokens.tab_text),
        });
        if let (Some(mut hit), Some(a11y)) = (btn_out.hit.clone(), btn_out.a11y.clone()) {
            hit.z = base_z;
            out.with_sub_control(key, hit, a11y, false);
            if btn_out.focusable {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(key))
                        .with_activation(unbound_input::ActivationPolicy::Button),
                );
            }
        } else if let Some(a11y) = btn_out.a11y.clone() {
            out.sub_a11y.push((key, a11y));
        }
        out.append_child_primitives(btn_out);
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    for (action, action_r) in desc.trailing_action_rects_scrolled(st.scroll_x) {
        shell_content_right = shell_content_right.max(action_r.max().x);
        emit_horizontal_tab_strip_action(
            node,
            false,
            &action,
            action_r,
            desc.z,
            tokens,
            next_motion_slot,
            &mut resolve_action_control,
            &mut out,
        );
        next_motion_slot = next_motion_slot.saturating_add(1);
    }

    out.end_focus_scope();

    let fallback_hit_rect = match desc.style {
        TabViewStyle::Standard => Some(desc.rect),
        TabViewStyle::ShellChrome => {
            let content_w = (shell_content_right - desc.rect.origin.x).clamp(0.0, desc.rect.size.x);
            (content_w > 0.0 && desc.rect.size.y > 0.0).then(|| {
                Rect::new(
                    desc.rect.origin.x,
                    desc.rect.origin.y,
                    content_w,
                    desc.rect.size.y,
                )
            })
        }
    };
    out.hit = fallback_hit_rect.map(|bounds| {
        HitRegion::new(node, CONTROL_LAYER, base_z.saturating_sub(1), bounds)
            .with_cursor(CursorKind::Pointer)
    });
    out.a11y = Some(A11yNode::new(Role::TabList, "Tabs", desc.rect));
    out
}

#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn emit_tabs_with_split_add_control_states(
    node: u64,
    desc: &TabsDesc,
    state: &TabsState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    resolve_tab_control: impl FnMut(usize) -> ControlState,
    resolve_close_control: impl FnMut(usize) -> ControlState,
    add_control: ControlState,
    add_dropdown_control: ControlState,
) -> WidgetOutput {
    let add_key = tab_add_node(node);
    let dropdown_key = tab_add_dropdown_node(node);
    let fallback = ControlState {
        disabled: add_control.disabled,
        ..ControlState::default()
    };
    emit_tabs_with_action_control_states(
        node,
        desc,
        state,
        text_ctx,
        resolve_tab_control,
        resolve_close_control,
        |action_key| {
            if action_key == add_key {
                add_control
            } else if action_key == dropdown_key {
                add_dropdown_control
            } else {
                fallback
            }
        },
    )
}

#[must_use]
pub fn emit_tabs_with_control_states(
    node: u64,
    desc: &TabsDesc,
    state: &TabsState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    resolve_tab_control: impl FnMut(usize) -> ControlState,
    resolve_close_control: impl FnMut(usize) -> ControlState,
    add_control: ControlState,
) -> WidgetOutput {
    let dropdown_control = ControlState {
        disabled: add_control.disabled,
        ..ControlState::default()
    };
    emit_tabs_with_split_add_control_states(
        node,
        desc,
        state,
        text_ctx,
        resolve_tab_control,
        resolve_close_control,
        add_control,
        dropdown_control,
    )
}

impl TabsDesc {
    #[must_use]
    pub fn titles(titles: &[&str]) -> Self {
        Self::new(Rect::ZERO, titles)
    }
}

impl UiWidget for TabsDesc {
    type State = crate::tabs::TabsState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup { orientation: unbound_input::RovingOrientation::Horizontal, activation: unbound_input::RovingActivation::FollowFocus };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let tab_w = self.effective_tab_width();
        let w = (self.shell_left_inset() + self.count() as f32 * tab_w + self.add_cluster_width())
            .max(self.rect.width())
            .max(200.0);
        Vec2::new(w, self.rect.height().max(crate::tabs::TAB_STRIP_HEIGHT))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::PointerDown { pos, .. } => {
                if desc.hit_test_non_tab_control(state.scroll_x, *pos) {
                    return WidgetReduceOutcome::consumed();
                }
                let left_origin = rect.origin.x + desc.strip_left_offset();
                let rel_x = pos.x - left_origin + state.scroll_x;
                let tab_w = desc.effective_tab_width().max(1.0);
                if rel_x >= 0.0 && pos.x <= left_origin + desc.strip_width() {
                    let idx = (rel_x / tab_w).floor() as usize;
                    if idx < desc.count() {
                        state.activate(&desc, idx);
                        state.snap(&desc);
                        return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx));
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                let count = desc.count();
                if count == 0 {
                    return WidgetReduceOutcome::ignored();
                }
                let action = match id.as_str() {
                    bc::NAV_LEFT | bc::TAB_PREV => unbound_input::NavAction::Left,
                    bc::NAV_RIGHT | bc::TAB_NEXT => unbound_input::NavAction::Right,
                    bc::NAV_HOME => unbound_input::NavAction::Home,
                    bc::NAV_END => unbound_input::NavAction::End,
                    bc::NAV_CONFIRM => unbound_input::NavAction::Confirm,
                    _ => return WidgetReduceOutcome::ignored(),
                };
                let focus_idx = if action == unbound_input::NavAction::Confirm {
                    ctx.active_sub_key
                        .and_then(|sub| {
                            (0..count)
                                .find(|&idx| crate::tabs::tab_item_node(ctx.host_key, idx) == sub)
                        })
                        .or(Some(state.active.min(count - 1)))
                } else {
                    Some(state.active.min(count - 1))
                };
                let outcome = unbound_input::step_nav(
                    unbound_input::NavTopology::Linear {
                        orientation: RovingOrientation::Horizontal,
                        wrap: true,
                    },
                    unbound_input::NavState {
                        focused_index: focus_idx,
                        selected_index: Some(state.active.min(count - 1)),
                        count,
                        page_size: 1,
                    },
                    action,
                    unbound_input::RovingActivation::FollowFocus,
                    None,
                );
                if let Some(idx) = outcome.selected_index.or(outcome.focused_index) {
                    state.activate(&desc, idx);
                    state.snap(&desc);
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::KeyDown(chord) => {
                let count = desc.count();
                if count == 0 || chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                let next = match chord.key {
                    KeyName::Named("Space") | KeyName::Char(' ') => ctx
                        .active_sub_key
                        .and_then(|sub| {
                            (0..count)
                                .find(|&idx| crate::tabs::tab_item_node(ctx.host_key, idx) == sub)
                        })
                        .or(Some(state.active.min(count - 1))),
                    _ => None,
                };
                if let Some(idx) = next {
                    state.activate(&desc, idx);
                    state.snap(&desc);
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let idle_sub = ControlState {
            disabled: control.disabled,
            ..ControlState::default()
        };
        crate::tabs::emit_tabs_with_control_states(
            node,
            &desc,
            state,
            text_ctx,
            |_idx| control,
            |_idx| idle_sub,
            idle_sub,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TAB_STRIP_ACTION_RADIUS;
    use unbound_icons::IconSource;

    fn desc() -> TabsDesc {
        TabsDesc::new(Rect::new(0.0, 0.0, 300.0, 36.0), &["One", "Two", "Three"])
    }

    fn shell_desc(width: f32, count: usize) -> TabsDesc {
        let items: Vec<TabItem> = (0..count)
            .map(|i| {
                TabItem::new(i as u64 + 1, format!("Tab {}", i + 1))
                    .with_icon(FluentIcon::Folder)
                    .with_tooltip(format!("Path {}", i + 1))
            })
            .collect();
        TabsDesc::new(Rect::new(0.0, 0.0, width, TAB_STRIP_HEIGHT), &[])
            .with_items(items)
            .with_addable(true)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
    }

    #[test]
    fn shell_chrome_active_tab_is_borderless_by_default_and_add_plus_is_1px() {
        let desc = shell_desc(720.0, 2);
        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();

        let active_out = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        for border_prim in &active_out.primitives[1..=3] {
            assert_eq!(
                border_prim.opacity(),
                0.0,
                "active ShellChrome tab must be borderless by default"
            );
        }

        let bordered_desc = desc.clone().with_shell_active_border(true);
        let bordered_out = emit_tab(
            &bordered_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(active_out.primitives.len(), bordered_out.primitives.len());
        for border_prim in &bordered_out.primitives[1..=3] {
            assert!(
                (border_prim.opacity() - 1.0).abs() < 1e-4,
                "bordered ShellChrome tab must render 1px border when opted in"
            );
        }

        let add_out = emit_tabs_add(99, &desc, ControlState::default(), tokens);
        assert_eq!(add_out.primitives.len(), 1);
        assert_eq!(add_out.primitives[0].radii(), [TAB_STRIP_ACTION_RADIUS; 4]);
        assert_eq!(add_out.icons.len(), 1);
        assert_eq!(add_out.icons[0].source, IconSource::fluent(FluentIcon::Plus));
        assert!(add_out.icons[0].motion_slot.is_some());
    }

    #[test]
    fn tabs_are_laid_out_left_to_right() {
        let desc = desc();
        assert_eq!(desc.tab_rect(0, 0.0).origin.x, 0.0);
        assert_eq!(desc.tab_rect(1, 0.0).origin.x, TAB_WIDTH);
        assert_eq!(desc.tab_rect(2, 0.0).origin.x, TAB_WIDTH * 2.0);
    }

    #[test]
    fn a_tab_past_the_strip_is_clipped_away() {
        let desc = desc();
        let third = desc.tab_rect(2, 0.0);
        assert_eq!(third.origin.x, 280.0);
        assert_eq!(third.size.x, 20.0);
    }

    #[test]
    fn scrolling_reveals_the_last_tab() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        assert_eq!(desc.max_scroll(), 120.0);
        assert!(state.scroll_by(&desc, 500.0));
        assert_eq!(state.scroll_x, 120.0);
        let third = desc.tab_rect(2, state.scroll_x);
        assert_eq!(third.origin.x, 160.0);
        assert_eq!(third.size.x, 140.0);
    }

    #[test]
    fn activating_a_tab_reveals_it() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        assert!(state.activate(&desc, 2));
        assert_eq!(state.scroll_x, 120.0);
        assert!(!state.activate(&desc, 2));
    }

    #[test]
    fn the_indicator_snaps_and_then_animates() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        let rest = state.indicator_rect(&desc);
        let expected_w = TAB_STANDARD_INDICATOR_MAX_WIDTH;
        let expected_x0 = (TAB_WIDTH - expected_w) * 0.5;
        assert!((rest.origin.x - expected_x0).abs() < 0.01);
        assert!((rest.size.x - expected_w).abs() < 0.01);
        assert!((rest.size.y - TAB_STANDARD_INDICATOR_HEIGHT).abs() < 0.01);

        state.activate(&desc, 1);
        state.sync(&desc);
        assert!(state.is_animating());
        for _ in 0..120 {
            state.advance(1.0 / 60.0);
        }
        let moved = state.indicator_rect(&desc);
        assert!((moved.origin.x - (TAB_WIDTH + expected_x0)).abs() < 1.0);
        assert!((moved.size.x - expected_w).abs() < 1.0);
    }

    #[test]
    fn the_indicator_clamps_when_the_active_tab_leaves_the_strip() {
        let desc = desc();
        let mut state = TabsState::new(2);
        state.snap(&desc);
        let indicator = state.indicator_rect(&desc);
        assert!((indicator.size.x - TAB_STANDARD_INDICATOR_MIN_WIDTH).abs() < 0.01);
        assert!(
            (indicator.origin.x - (280.0 + (20.0 - TAB_STANDARD_INDICATOR_MIN_WIDTH) * 0.5)).abs()
                < 0.01
        );
    }

    #[test]
    fn standard_selector_bar_hides_bottom_rule_and_uses_rounded_pill_indicator() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        let tokens = TabsTokens::standard();
        assert_eq!(tokens.tab_active, Token::TAB_ACTIVE_FILL_ADAPTIVE);
        assert_eq!(tokens.tab_text_active, Token::TAB_ACTIVE_TEXT_ADAPTIVE);
        assert_eq!(tokens.tab_active_border, Token::NONE);
        assert_eq!(tokens.indicator, Token::NONE);

        let strip = emit_tabs_strip(&desc, &state, tokens);
        assert_eq!(strip.primitives.len(), 3);
        assert!(
            strip.primitives[1].opacity() <= 1e-4,
            "Standard SelectorBar strip must hide full-width bottom divider while preserving 3-primitive shape"
        );
        let indicator = strip.primitives[2];
        assert!(
            indicator.opacity() <= 1e-4,
            "Standard SelectorBar must not draw hardcoded bottom primary bar"
        );
        assert!(
            (indicator.radii()[0] - TAB_STANDARD_INDICATOR_RADIUS).abs() < 0.05,
            "Standard SelectorBar pill radius must be 1.5px, got {}",
            indicator.radii()[0]
        );

        let active_idle = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        assert_eq!(
            active_idle.primitives[0].fill_token_or_uv,
            u32::from(Token::TAB_ACTIVE_FILL_ADAPTIVE.raw())
        );
        let active_hover = emit_tab(
            &desc,
            &state,
            0,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            active_hover.primitives[0].fill_token_or_uv,
            u32::from(Token::TAB_ACTIVE_FILL_ADAPTIVE.raw())
        );
        let inactive_hover = emit_tab(
            &desc,
            &state,
            1,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            inactive_hover.primitives[0].fill_token_or_uv,
            u32::from(tokens.tab_hover.raw())
        );
    }

    #[test]
    fn standard_tabs_support_all_three_tab_active_styles_and_floating_metrics() {
        let metrics = FloatingMetrics::for_preset(
            unbound_theme::FloatingSpacingPreset::Standard,
            unbound_theme::CornerContext::default(),
            1.0,
        );
        let mut state = TabsState::new(0);

        let adaptive_desc = desc()
            .with_active_style(TabActiveStyle::AdaptiveMonochrome)
            .with_floating_metrics(metrics);
        state.snap(&adaptive_desc);
        let adaptive_tokens = TabsTokens::for_desc(&adaptive_desc);
        assert_eq!(adaptive_tokens.tab_active, Token::TAB_ACTIVE_FILL_ADAPTIVE);
        assert_eq!(
            adaptive_tokens.tab_text_active,
            Token::TAB_ACTIVE_TEXT_ADAPTIVE
        );
        assert_eq!(adaptive_tokens.tab_active_border, Token::NONE);
        let adaptive_out = emit_tab(
            &adaptive_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            adaptive_tokens,
        );
        assert_eq!(adaptive_out.primitives[0].radii(), [metrics.seg_item_radius; 4]);
        assert_eq!(
            adaptive_out.primitives[0].fill_token_or_uv,
            u32::from(Token::TAB_ACTIVE_FILL_ADAPTIVE.raw())
        );
        assert_eq!(
            adaptive_out.primitives[0].border_token_or_tex,
            u32::from(Token::NONE.raw())
        );

        let accent_soft_desc = desc().with_active_style(TabActiveStyle::TranslucentAccentBorder);
        let accent_soft_tokens = TabsTokens::for_desc(&accent_soft_desc);
        assert_eq!(
            accent_soft_tokens.tab_active,
            Token::TAB_ACTIVE_FILL_ACCENT_SOFT
        );
        assert_eq!(accent_soft_tokens.tab_text_active, Token::TEXT_PRIMARY);
        assert_eq!(
            accent_soft_tokens.tab_active_border,
            Token::TAB_ACTIVE_BORDER_ACCENT_SOFT
        );
        let accent_soft_out = emit_tab(
            &accent_soft_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            accent_soft_tokens,
        );
        assert_eq!(
            accent_soft_out.primitives[0].fill_token_or_uv,
            u32::from(Token::TAB_ACTIVE_FILL_ACCENT_SOFT.raw())
        );
        assert_eq!(
            accent_soft_out.primitives[0].border_token_or_tex,
            u32::from(Token::TAB_ACTIVE_BORDER_ACCENT_SOFT.raw())
        );
        assert!(accent_soft_out.primitives[0].border_width > 0);

        let solid_desc = desc().with_active_style(TabActiveStyle::SolidAccent);
        let solid_tokens = TabsTokens::for_desc(&solid_desc);
        assert_eq!(solid_tokens.tab_active, Token::PRIMARY);
        assert_eq!(solid_tokens.tab_text_active, Token::ON_PRIMARY);
        assert_eq!(solid_tokens.tab_active_border, Token::NONE);
        let solid_out = emit_tab(
            &solid_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            solid_tokens,
        );
        assert_eq!(
            solid_out.primitives[0].fill_token_or_uv,
            u32::from(Token::PRIMARY.raw())
        );
    }

    #[test]
    fn the_close_affordance_only_exists_when_the_tab_is_wide_enough() {
        let desc = desc();
        assert!(desc.close_rect(0, 0.0).is_some());
        assert!(desc.close_rect(2, 0.0).is_none(), "20 px is too narrow");
        let wide = desc.clone().with_tab_width(80.0);
        assert!(wide.close_rect(2, 0.0).is_some());
    }

    #[test]
    fn the_add_button_sits_at_the_trailing_edge() {
        let desc = desc().with_addable(true);
        let add = desc.add_rect().expect("addable");
        assert_eq!(add.origin.x, 300.0 - TAB_STRIP_HEIGHT);
        assert_eq!(desc.strip_width(), 300.0 - TAB_STRIP_HEIGHT);
    }

    #[test]
    fn arrow_keys_wrap_and_home_end_jump() {
        let desc = desc();
        assert_eq!(reduce_tabs_key(&desc, 0, TabsKey::Left), 2);
        assert_eq!(reduce_tabs_key(&desc, 2, TabsKey::Right), 0);
        assert_eq!(reduce_tabs_key(&desc, 1, TabsKey::Home), 0);
        assert_eq!(reduce_tabs_key(&desc, 1, TabsKey::End), 2);
    }

    #[test]
    fn a_tab_is_pickable_and_the_active_tab_is_selected() {
        let desc = desc();
        let state = TabsState::new(1);
        let tokens = TabsTokens::standard();
        let output = emit_tab(&desc, &state, 1, ControlState::default(), &[], tokens);
        let hit = output.hit.expect("a tab is pickable");
        assert_eq!(hit.node, 2);
        let a11y = output.a11y.expect("a tab is reachable");
        assert_eq!(a11y.role, Role::Tab);
        assert!(a11y.selected);
        assert_eq!(a11y.label, "Two");
    }

    #[test]
    fn a_hovered_tab_paints_the_hover_fill() {
        let desc = desc();
        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();
        let output = emit_tab(
            &desc,
            &state,
            1,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.tab_hover.raw() as u32
        );
    }

    #[test]
    fn the_close_button_is_its_own_control() {
        let desc = desc();
        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();
        let output = emit_tab_close(77, &desc, &state, 0, ControlState::default(), tokens);
        let hit = output.hit.expect("the close button is pickable");
        assert_eq!(hit.node, 77);
        assert_eq!(
            output.payloads.len(),
            2,
            "the close icon's two curve strokes must retain their GPU payloads"
        );
        let a11y = output.a11y.expect("the close button is reachable");
        assert_eq!(a11y.role, Role::Button);
        assert_eq!(a11y.label, "Close One");
    }

    #[test]
    fn the_strip_paints_the_indicator() {
        let desc = desc();
        let mut state = TabsState::new(0);
        state.snap(&desc);
        let output = emit_tabs_strip(&desc, &state, TabsTokens::standard());
        assert_eq!(output.primitives.len(), 3);
    }

    #[test]
    fn adaptive_width_clamps_between_min_and_max_and_triggers_overflow() {
        let wide = shell_desc(800.0, 2);
        assert_eq!(wide.effective_tab_width(), TAB_MAX_WIDTH);
        assert!(!wide.is_overflowing());
        assert!(wide.tab_rect(0, 0.0).origin.x >= TAB_SHELL_CORNER_RADIUS);
        let add = wide.add_rect().expect("addable");
        assert_eq!(
            add.origin.x,
            TAB_SHELL_LEFT_INSET + TAB_MAX_WIDTH * 2.0 + TAB_ADD_GAP
        );
        assert_eq!(add.size.x, TAB_ADD_WIDTH);
        assert_eq!(add.size.y, TAB_ADD_HEIGHT);

        let medium = shell_desc(636.0 + TAB_SHELL_LEFT_INSET, 4);
        assert_eq!(medium.effective_tab_width(), 150.0);
        assert!(!medium.is_overflowing());

        let narrow = shell_desc(436.0 + TAB_SHELL_LEFT_INSET, 6);
        assert_eq!(narrow.effective_tab_width(), TAB_MIN_WIDTH);
        assert!(narrow.is_overflowing());
        assert_eq!(narrow.max_scroll(), 6.0 * TAB_MIN_WIDTH - 400.0);
        let docked_add = narrow.add_rect().expect("addable");
        assert_eq!(
            docked_add.origin.x,
            436.0 + TAB_SHELL_LEFT_INSET - TAB_ADD_WIDTH
        );
    }

    #[test]
    fn shell_chrome_keeps_constant_primitive_count_across_24_states() {
        let desc = shell_desc(600.0, 3);
        let tokens = TabsTokens::standard();
        let mut counts = Vec::new();
        for active in [0usize, 1] {
            let state = TabsState::new(active);
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected: active == 0,
                        };
                        let out = emit_tab(&desc, &state, 0, control, &[], tokens);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn shell_chrome_selected_card_has_top_and_side_borders_without_bottom_stroke() {
        let desc = shell_desc(600.0, 3).with_shell_active_border(true);
        assert!(!desc.shell_bottom_divider);
        let state = TabsState::new(1);
        let tokens = TabsTokens::shell_chrome();

        let strip = emit_tabs_strip(&desc, &state, tokens);
        assert_eq!(strip.primitives.len(), 3);
        assert_eq!(strip.primitives[1].opacity(), 0.0);
        assert_eq!(strip.primitives[2].opacity(), 0.0);

        let divided_desc = desc.clone().with_shell_bottom_divider(true);
        let divided_strip = emit_tabs_strip(&divided_desc, &state, tokens);
        assert_eq!(divided_strip.primitives.len(), 3);
        let active_rect = divided_desc.tab_rect(1, 0.0);
        assert_eq!(
            divided_strip.primitives[1].size[0],
            (active_rect.origin.x - TAB_SHELL_CORNER_RADIUS).max(0.0)
        );
        assert_eq!(divided_strip.primitives[1].opacity(), 1.0);
        assert_eq!(
            divided_strip.primitives[2].local_pos[0],
            active_rect.max().x + TAB_SHELL_CORNER_RADIUS
        );
        assert_eq!(divided_strip.primitives[2].opacity(), 1.0);

        let active_tab = emit_tab(&desc, &state, 1, ControlState::default(), &[], tokens);
        assert_eq!(
            active_tab.primitives[0].fill_token_or_uv,
            u32::from(Token::CHROME_SURFACE.raw())
        );
        assert_eq!(
            active_tab.primitives[5].prim_type(),
            PrimType::ConcaveCorner
        );
        assert_eq!(
            active_tab.primitives[6].prim_type(),
            PrimType::ConcaveCorner
        );
        assert_eq!(active_tab.primitives[5].opacity(), 1.0);
        assert_eq!(active_tab.primitives[6].opacity(), 1.0);
        assert_eq!(active_tab.primitives[1].opacity(), 1.0);
        assert_eq!(active_tab.primitives[2].opacity(), 1.0);
        assert_eq!(active_tab.primitives[3].opacity(), 1.0);
        assert_eq!(active_tab.primitives[4].opacity(), 0.0);

        let adjacent_inactive = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        assert_eq!(adjacent_inactive.primitives[1].opacity(), 0.0);
        assert_eq!(adjacent_inactive.primitives[4].opacity(), 0.0);

        let state_last = TabsState::new(2);
        let non_adjacent = emit_tab(&desc, &state_last, 0, ControlState::default(), &[], tokens);
        assert_eq!(non_adjacent.primitives[4].opacity(), 1.0);
        assert_eq!(non_adjacent.primitives[4].size, [1.0, 16.0]);
    }

    #[test]
    fn close_hit_is_independent_and_middle_and_right_click_emit_events() {
        let mut desc = shell_desc(600.0, 3);
        desc.items[2] = desc.items[2].clone().pinned();
        assert!(
            desc.close_rect(2, 0.0).is_none(),
            "pinned tabs must not render a close button"
        );

        let mut state = TabsState::new(0);
        let close_rect = desc.close_rect(1, 0.0).expect("tab 1 is closable");
        assert_eq!(close_rect.size.x, TAB_CLOSE_HIT_SIZE);
        assert_eq!(close_rect.size.y, TAB_CLOSE_HIT_SIZE);

        let close_evt = desc.handle_left_click(&mut state, close_rect.center());
        assert_eq!(
            close_evt,
            Some(TabViewEvent::CloseRequested { id: 2, index: 1 })
        );
        assert_eq!(state.active, 0);

        let label_center = desc.label_rect(1, 0.0).center();
        let select_evt = desc.handle_left_click(&mut state, label_center);
        assert_eq!(select_evt, Some(TabViewEvent::Selected { id: 2, index: 1 }));
        assert_eq!(state.active, 1);

        let add_center = desc.add_rect().expect("addable").center();
        assert_eq!(
            desc.handle_left_click(&mut state, add_center),
            Some(TabViewEvent::AddClicked)
        );

        let tab0_center = desc.tab_rect(0, 0.0).center();
        let right_pos = Vec2::new(tab0_center.x + 2.4, tab0_center.y);
        assert_eq!(
            desc.handle_right_click(&state, right_pos),
            Some(TabViewEvent::ContextMenuRequested {
                id: 1,
                index: 0,
                screen_pos: [right_pos.x.round() as i32, right_pos.y.round() as i32],
            })
        );
    }

    #[test]
    fn tab_item_widget_icon_precedence_and_external_texture_emission() {
        let plain = TabItem::new(1, "Plain");
        assert_eq!(plain.effective_icon(), WidgetIcon::None);

        let vec_tab = TabItem::new(2, "Docs").with_icon(FluentIcon::Folder);
        assert_eq!(
            vec_tab.effective_icon(),
            WidgetIcon::fluent(FluentIcon::Folder)
        );

        let tex_tab = TabItem::new(3, "Preview")
            .with_icon(FluentIcon::Folder)
            .with_widget_icon(WidgetIcon::external_texture(52));
        assert_eq!(tex_tab.effective_icon(), WidgetIcon::external_texture(52));

        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 480.0, TAB_STRIP_HEIGHT), &[])
            .with_items(vec![tex_tab]);
        assert!(desc.icon_rect(0, 0.0).is_some());

        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();
        let out = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        let cmd = out.icons.first().expect("tab external icon draw command");
        assert_eq!(cmd.source, IconSource::external_texture(52));
        assert_eq!(cmd.options.size, Some(16.0));
        assert!(!cmd.options.disabled);
    }

    #[test]
    fn tab_sub_node_keys_are_deterministic_and_distinct() {
        let tabs_key = 0x1234_5678u64;
        let add = tab_add_node(tabs_key);
        assert_ne!(add, tabs_key);
        let mut keys = vec![tabs_key, add];
        for idx in 0..8 {
            let item = tab_item_node(tabs_key, idx);
            let close = tab_close_node(tabs_key, idx);
            assert_eq!(item, tab_item_node(tabs_key, idx));
            assert_eq!(close, tab_close_node(tabs_key, idx));
            assert!(!keys.contains(&item), "duplicate tab item key at {idx}");
            assert!(!keys.contains(&close), "duplicate tab close key at {idx}");
            assert_ne!(item, close);
            keys.push(item);
            keys.push(close);
        }
    }

    #[test]
    fn close_icon_curve_span_matches_win11_geometry() {
        let desc = shell_desc(600.0, 2);
        let state = TabsState::new(0);
        let tokens = TabsTokens::standard();
        let out = emit_tab_close(
            tab_close_node(99, 0),
            &desc,
            &state,
            0,
            ControlState::default(),
            tokens,
        );
        let curves: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Curve)
            .collect();
        assert_eq!(
            curves.len(),
            2,
            "close icon must emit two diagonal curve strokes"
        );
        for curve in curves {
            let payload = out
                .payloads
                .get(curve.extra_payload_idx as usize)
                .expect("curve payload in bounds");
            let dx = (payload.p2[0] - payload.p0[0]).abs();
            let dy = (payload.p2[1] - payload.p0[1]).abs();
            assert!(
                (8.0..=9.0).contains(&dx) && (8.0..=9.0).contains(&dy),
                "expected 8..=9px close cross span, got dx={dx}, dy={dy}"
            );
        }
    }

    #[test]
    fn declarative_multi_tab_rebases_payloads_and_registers_sub_hits() {
        use crate::ergonomics::{TextCtx, UiWidget};

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 720.0, TAB_STRIP_HEIGHT), &[])
            .with_items(vec![
                TabItem::new(1, "Alpha"),
                TabItem::new(2, "Beta").with_icon(FluentIcon::Folder),
                TabItem::new(3, "Gamma").with_widget_icon(WidgetIcon::external_texture(52)),
            ])
            .with_addable(true)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default());
        let state = TabsState::new(1);
        let tabs_key = 4242u64;
        let out = desc.emit_laid_out(
            tabs_key,
            desc.rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        let close_rects: Vec<Rect> = (0..3).filter_map(|i| desc.close_rect(i, 0.0)).collect();
        assert_eq!(close_rects.len(), 3);

        let mut seen_payload_indices = std::collections::HashSet::new();
        let mut close_curve_count = 0usize;
        let mut glyph_count = 0usize;
        for prim in &out.primitives {
            if WidgetOutput::primitive_uses_payload(prim) {
                let idx = prim.extra_payload_idx as usize;
                assert!(
                    idx < out.payloads.len(),
                    "payload index {idx} out of bounds ({})",
                    out.payloads.len()
                );
                assert!(
                    seen_payload_indices.insert(idx),
                    "duplicate extra_payload_idx {idx} detected across tabs"
                );
                if prim.prim_type() == PrimType::Curve {
                    let center = Vec2::new(
                        prim.local_pos[0] + prim.size[0] * 0.5,
                        prim.local_pos[1] + prim.size[1] * 0.5,
                    );
                    if close_rects.iter().any(|r| r.contains_point(center)) {
                        close_curve_count += 1;
                        let payload = &out.payloads[idx];
                        let dx = (payload.p2[0] - payload.p0[0]).abs();
                        let dy = (payload.p2[1] - payload.p0[1]).abs();
                        assert!(
                            (8.0..=9.0).contains(&dx) && (8.0..=9.0).contains(&dy),
                            "close curve payload {idx} collapsed or out of range: dx={dx}, dy={dy}"
                        );
                    }
                } else if matches!(prim.prim_type(), PrimType::Glyph | PrimType::GlyphColor) {
                    glyph_count += 1;
                }
            }
        }
        assert_eq!(
            close_curve_count, 6,
            "expected 6 close curves across 3 tabs"
        );
        assert!(
            glyph_count >= 3,
            "expected title glyphs across 3 tabs, got {glyph_count}"
        );
        assert!(
            out.icons
                .iter()
                .any(|c| c.source == IconSource::fluent(FluentIcon::Folder)),
            "expected FluentIcon::Folder draw command"
        );
        assert!(
            out.icons
                .iter()
                .any(|c| c.source == IconSource::external_texture(52)),
            "expected external texture 52 draw command"
        );

        let item_hit_0 = out
            .sub_hits
            .iter()
            .find(|h| h.node == tab_item_node(tabs_key, 0))
            .expect("tab 0 sub_hit");
        let close_hit_0 = out
            .sub_hits
            .iter()
            .find(|h| h.node == tab_close_node(tabs_key, 0))
            .expect("tab 0 close sub_hit");
        assert!(
            close_hit_0.z > item_hit_0.z,
            "close button z ({}) must be above tab item z ({})",
            close_hit_0.z,
            item_hit_0.z
        );
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.node == tab_add_node(tabs_key)),
            "add button sub_hit must be registered"
        );
    }

    #[test]
    fn fluent_shell_tab_metrics_match_win11_scale() {
        assert!((TAB_STRIP_HEIGHT - 48.0).abs() < f32::EPSILON);
        assert!((36.0..=38.0).contains(&TAB_SHELL_ITEM_HEIGHT));
        assert!((TAB_CLOSE - 12.0).abs() < f32::EPSILON);

        let desc = shell_desc(600.0, 2);
        let tab0 = desc.tab_rect(0, 0.0);
        assert!((tab0.origin.y - TAB_SHELL_TOP_INSET).abs() < f32::EPSILON);
        assert!((tab0.size.y - TAB_SHELL_ITEM_HEIGHT).abs() < f32::EPSILON);
    }

    #[test]
    fn tab_drag_out_emits_tear_off_with_dpi_conversion_and_reorders_inside() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 480.0, 40.0),
            &["Tab A", "Tab B", "Tab C"],
        );
        let mut state = TabsState::new(0);

        let tab0_center = desc.tab_rect(0, 0.0).center();
        let press_ev = desc.handle_pointer_press(&mut state, tab0_center);
        assert!(matches!(
            press_ev,
            Some(TabViewEvent::Selected { index: 0, .. })
        ));
        let tab1_center = desc.tab_rect(1, 0.0).center();
        let reorder_ev = desc.handle_pointer_move(
            &mut state,
            tab1_center,
            Some(Rect::new(0.0, 0.0, 800.0, 600.0)),
        );
        assert!(matches!(
            reorder_ev,
            Some(TabViewEvent::Reordered {
                from_index: 0,
                to_index: 1,
                ..
            })
        ));
        let drop_inside =
            desc.handle_pointer_release(&mut state, tab1_center, (100, 50), Some((1200, 900)), 1.5);
        assert!(drop_inside.is_none());

        let press_ev2 = desc.handle_pointer_press(&mut state, tab0_center);
        assert!(press_ev2.is_some());
        let outside_pos = Vec2::new(220.0, 120.0);
        let move_out = desc.handle_pointer_move(
            &mut state,
            outside_pos,
            Some(Rect::new(0.0, 0.0, 800.0, 600.0)),
        );
        assert_eq!(
            move_out,
            Some(TabViewEvent::TearOffThresholdCrossed {
                id: desc.items[0].id,
                index: 0,
                pos_logical: outside_pos,
            })
        );
        assert!(state.dragging.is_some_and(|d| d.detached));

        let tear_ev =
            desc.handle_pointer_release(&mut state, outside_pos, (100, 50), Some((1200, 900)), 1.5);
        assert_eq!(
            tear_ev,
            Some(TabViewEvent::TearOffRequested {
                id: desc.items[0].id,
                index: 0,
                screen_pos: [100 + 330, 50 + 180],
            })
        );
        assert!(state.dragging.is_none());
    }

    #[test]
    fn split_add_dropdown_reserves_width_emits_constant_primitives_and_dispatches_event() {
        let desc = shell_desc(640.0, 2).with_add_dropdown(true);
        let base_desc = shell_desc(640.0, 2);
        let divider_span = TAB_ADD_SPLIT_DIVIDER_GAP * 2.0 + TAB_ADD_SPLIT_DIVIDER_W;
        assert_eq!(
            base_desc.strip_width() - desc.strip_width(),
            divider_span + TAB_ADD_DROPDOWN_WIDTH
        );
        let add_r = desc.add_rect().expect("add rect");
        let drop_r = desc.add_dropdown_rect().expect("dropdown rect");
        assert_eq!(drop_r.origin.x, add_r.max().x + divider_span);
        assert_eq!(drop_r.size.x, TAB_ADD_DROPDOWN_WIDTH);
        assert_eq!(drop_r.size.y, add_r.size.y);

        let mut state = TabsState::new(0);
        assert_eq!(
            desc.handle_left_click(&mut state, drop_r.center()),
            Some(TabViewEvent::AddDropdownClicked { anchor: drop_r })
        );

        let tokens = TabsTokens::shell_chrome();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    let ctrl = ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected: false,
                    };
                    let out =
                        emit_tabs_add_dropdown(tab_add_dropdown_node(42), &desc, 0.0, ctrl, tokens);
                    counts.push(out.primitives.len());
                }
            }
        }
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn tab_item_opacity_and_icon_badge_propagate() {
        let tab = TabItem::new(1, "Work")
            .with_icon(FluentIcon::Folder)
            .with_opacity(0.5)
            .with_icon_badge(Some((FluentIcon::Lock, Some(Token::ACCENT))));
        assert!((tab.opacity - 0.5).abs() < 0.001);

        let desc =
            TabsDesc::new(Rect::new(0.0, 0.0, 400.0, TAB_STRIP_HEIGHT), &[]).with_items(vec![tab]);
        let state = TabsState::default();
        let label = [GlyphQuad {
            rect: Rect::new(40.0, 12.0, 10.0, 12.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            msdf: false,
            color: false,
            phase: 0,
        }];
        let out = emit_tab(
            &desc,
            &state,
            0,
            ControlState::default(),
            &label,
            TabsTokens::standard(),
        );
        assert_eq!(out.icons.len(), 2);
        assert!((out.icons[0].options.opacity - 0.5).abs() < 0.001);
        assert!((out.icons[1].options.opacity - 1.0).abs() < 0.001);
        assert!(out.icons[1].rect.min().x >= out.icons[0].rect.min().x);
        assert!(out.icons[1].rect.max().x <= out.icons[0].rect.max().x);

        let glyph = out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Glyph)
            .expect("tab glyph");
        assert!((glyph.opacity() - 0.5).abs() < 0.02);
    }

    #[test]
    fn tab_item_border_highlight_propagates_in_standard_and_shell_styles() {
        let tab = TabItem::new(7, "Pinned").with_border_highlight(Some(Token::PRIMARY));
        let plain_tab = TabItem::new(8, "Plain");
        assert_eq!(tab.border_highlight, Some(Token::PRIMARY));

        let std_desc = TabsDesc::new(Rect::new(0.0, 0.0, 400.0, TAB_STRIP_HEIGHT), &[])
            .with_items(vec![tab.clone(), plain_tab.clone()]);
        let state = TabsState::default();
        let std_rect = std_desc.tab_rect(0, state.scroll_x);
        let std_out = emit_tab(
            &std_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            TabsTokens::standard(),
        );
        let std_plain = emit_tab(
            &std_desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::standard(),
        );
        assert_eq!(std_out.primitives[0].border_width, 0);
        assert_eq!(std_out.primitives.len(), std_plain.primitives.len());
        let std_outline = std_out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("standard tab highlight outset outline");
        assert_eq!(
            std_outline.border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );
        assert_eq!(std_outline.border_width, unbound_math::f16::f32_to_f16(1.5));
        assert!((std_outline.opacity() - 1.0).abs() < 0.01);
        assert!((std_outline.local_pos[0] - (std_rect.origin.x - 1.5)).abs() < 1e-3);
        assert!((std_outline.local_pos[1] - (std_rect.origin.y - 1.5)).abs() < 1e-3);
        assert!((std_outline.size[0] - (std_rect.size.x + 3.0)).abs() < 1e-3);
        assert!((std_outline.size[1] - (std_rect.size.y + 3.0)).abs() < 1e-3);
        assert_eq!(
            std_outline.corner_radii,
            unbound_math::f16::pack_radii([TAB_STANDARD_CORNER_RADIUS + 1.5; 4])
        );
        let std_plain_outline = std_plain
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("plain standard tab keeps constant stroke slot");
        assert_eq!(std_plain_outline.opacity(), 0.0);

        let shell_desc = TabsDesc::new(Rect::new(0.0, 0.0, 400.0, TAB_STRIP_HEIGHT), &[])
            .with_style(TabViewStyle::ShellChrome)
            .with_items(vec![tab, plain_tab]);
        let shell_rect = shell_desc.tab_rect(0, state.scroll_x);
        let shell_out = emit_tab(
            &shell_desc,
            &state,
            0,
            ControlState::default(),
            &[],
            TabsTokens::standard(),
        );
        assert_eq!(shell_out.primitives[0].border_width, 0);
        let shell_outline = shell_out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("shell chrome tab highlight outset outline");
        assert_eq!(
            shell_outline.border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );
        assert_eq!(
            shell_outline.border_width,
            unbound_math::f16::f32_to_f16(1.5)
        );
        assert!((shell_outline.opacity() - 1.0).abs() < 0.01);
        assert!((shell_outline.local_pos[0] - (shell_rect.origin.x - 1.5)).abs() < 1e-3);
        assert!((shell_outline.local_pos[1] - (shell_rect.origin.y - 1.5)).abs() < 1e-3);
        assert!((shell_outline.size[0] - (shell_rect.size.x + 3.0)).abs() < 1e-3);
        assert!((shell_outline.size[1] - (shell_rect.size.y + 3.0)).abs() < 1e-3);
        assert_eq!(
            shell_outline.corner_radii,
            unbound_math::f16::pack_radii([
                TAB_SHELL_CORNER_RADIUS + 1.5,
                TAB_SHELL_CORNER_RADIUS + 1.5,
                0.0,
                0.0,
            ])
        );
    }

    #[test]
    fn shell_chrome_empty_right_space_passes_hit_through_to_title_bar_drag() {
        use crate::ergonomics::TextCtx;
        use crate::title_bar::TITLE_BAR_DRAG_ID;

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let tabs_key = 9001u64;
        let title_bar_rect = Rect::new(0.0, 0.0, 960.0, TAB_STRIP_HEIGHT);
        let collect_regions = |out: &WidgetOutput| -> Vec<HitRegion> {
            let mut regions = vec![HitRegion::new(
                TITLE_BAR_DRAG_ID,
                unbound_input::HitLayer::Canvas,
                0,
                title_bar_rect,
            )];
            if let Some(hit) = out.hit.clone() {
                regions.push(hit);
            }
            regions.extend(out.sub_hits.iter().cloned());
            regions
        };

        let desc_split = TabsDesc::new(Rect::new(40.0, 0.0, 720.0, TAB_STRIP_HEIGHT), &[])
            .with_items(vec![TabItem::new(1, "Alpha"), TabItem::new(2, "Beta")])
            .with_addable(true)
            .with_add_dropdown(true)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default());
        let state = TabsState::new(0);
        let out_split = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc_split,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        let add_r = desc_split.add_rect().expect("add button rect");
        let drop_r = desc_split.add_dropdown_rect().expect("dropdown rect");
        let fallback_hit = out_split
            .hit
            .as_ref()
            .expect("ShellChrome with content must emit contracted fallback hit");
        assert!((fallback_hit.bounds.origin.x - desc_split.rect.origin.x).abs() < 1e-4);
        assert!((fallback_hit.bounds.max().x - drop_r.max().x).abs() < 1e-4);
        assert!(fallback_hit.bounds.max().x < desc_split.rect.max().x);

        let regions_split = collect_regions(&out_split);
        let tab0_center = desc_split.label_rect(0, 0.0).center();
        assert_eq!(
            unbound_input::pick(&regions_split, tab0_center).map(|h| h.node),
            Some(tab_item_node(tabs_key, 0))
        );
        assert_eq!(
            unbound_input::pick(&regions_split, add_r.center()).map(|h| h.node),
            Some(tab_add_node(tabs_key))
        );
        assert_eq!(
            unbound_input::pick(&regions_split, drop_r.center()).map(|h| h.node),
            Some(tab_add_dropdown_node(tabs_key))
        );
        let gap_x = (desc_split.tab_rect(1, 0.0).max().x + add_r.origin.x) * 0.5;
        assert_eq!(
            unbound_input::pick(&regions_split, Vec2::new(gap_x, TAB_STRIP_HEIGHT * 0.5))
                .map(|h| h.node),
            Some(tabs_key)
        );
        let empty_right = Vec2::new(drop_r.max().x + 24.0, TAB_STRIP_HEIGHT * 0.5);
        assert_eq!(
            unbound_input::pick(&regions_split, empty_right).map(|h| h.node),
            Some(TITLE_BAR_DRAG_ID)
        );

        let desc_add = desc_split.clone().with_add_dropdown(false);
        let out_add = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc_add,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        let add_only_r = desc_add.add_rect().expect("add-only rect");
        let hit_add = out_add.hit.as_ref().expect("fallback hit");
        assert!((hit_add.bounds.max().x - add_only_r.max().x).abs() < 1e-4);
        let regions_add = collect_regions(&out_add);
        assert_eq!(
            unbound_input::pick(
                &regions_add,
                Vec2::new(add_only_r.max().x + 12.0, TAB_STRIP_HEIGHT * 0.5),
            )
            .map(|h| h.node),
            Some(TITLE_BAR_DRAG_ID)
        );

        let desc_no_add = desc_add.clone().with_addable(false);
        let out_no_add = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc_no_add,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        let last_tab_r = desc_no_add.tab_rect(1, 0.0);
        let hit_no_add = out_no_add.hit.as_ref().expect("fallback hit");
        assert!((hit_no_add.bounds.max().x - last_tab_r.max().x).abs() < 1e-4);
        let regions_no_add = collect_regions(&out_no_add);
        assert_eq!(
            unbound_input::pick(
                &regions_no_add,
                Vec2::new(last_tab_r.max().x + 12.0, TAB_STRIP_HEIGHT * 0.5),
            )
            .map(|h| h.node),
            Some(TITLE_BAR_DRAG_ID)
        );

        let desc_empty = TabsDesc::new(Rect::new(40.0, 0.0, 720.0, TAB_STRIP_HEIGHT), &[])
            .with_addable(false)
            .with_style(TabViewStyle::ShellChrome);
        let out_empty = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc_empty,
            &TabsState::default(),
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        assert!(out_empty.hit.is_none());
        let regions_empty = collect_regions(&out_empty);
        assert_eq!(
            unbound_input::pick(&regions_empty, Vec2::new(100.0, TAB_STRIP_HEIGHT * 0.5))
                .map(|h| h.node),
            Some(TITLE_BAR_DRAG_ID)
        );
    }

    #[test]
    fn standard_style_keeps_full_width_fallback_hit_region() {
        use crate::ergonomics::TextCtx;
        use crate::title_bar::TITLE_BAR_DRAG_ID;

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let tabs_key = 9002u64;
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 720.0, TAB_STRIP_HEIGHT),
            &["One", "Two"],
        )
        .with_addable(false)
        .with_style(TabViewStyle::Standard);
        let state = TabsState::new(0);
        let out = emit_tabs_with_split_add_control_states(
            tabs_key,
            &desc,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
            ControlState::default(),
        );
        let hit = out.hit.as_ref().expect("Standard mode fallback hit");
        assert_eq!(hit.bounds, desc.rect);

        let mut regions = vec![HitRegion::new(
            TITLE_BAR_DRAG_ID,
            unbound_input::HitLayer::Canvas,
            0,
            desc.rect,
        )];
        regions.push(hit.clone());
        regions.extend(out.sub_hits.iter().cloned());
        let right_empty = Vec2::new(680.0, TAB_STRIP_HEIGHT * 0.5);
        assert_eq!(
            unbound_input::pick(&regions, right_empty).map(|h| h.node),
            Some(tabs_key)
        );
    }

    #[test]
    fn tabs_strip_and_tab_emit_tablist_and_position_in_set() {
        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 320.0, 36.0), &["First", "Second"]);
        let state = TabsState::new(1);
        let strip = emit_tabs_strip(&desc, &state, TabsTokens::standard());
        let strip_a11y = strip.a11y.expect("tabs strip a11y");
        assert_eq!(strip_a11y.role, Role::TabList);
        assert_eq!(strip_a11y.size_of_set, Some(2));

        let tab = emit_tab(
            &desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::standard(),
        );
        let tab_a11y = tab.a11y.expect("tab a11y");
        assert_eq!(tab_a11y.role, Role::Tab);
        assert_eq!(tab_a11y.pos_in_set, Some(2));
        assert_eq!(tab_a11y.size_of_set, Some(2));
        assert!(tab_a11y.selected);
    }

    #[test]
    fn tab_drag_emits_tear_off_threshold_crossed_immediately_at_36dp_and_keeps_release_compat() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 480.0, 40.0),
            &["Tab A", "Tab B", "Tab C"],
        );
        let mut state = TabsState::new(0);
        let win_bounds = Some(Rect::new(0.0, 0.0, 800.0, 600.0));

        let tab1_center = desc.tab_rect(1, 0.0).center();
        assert!(matches!(
            desc.handle_pointer_press(&mut state, tab1_center),
            Some(TabViewEvent::Selected { index: 1, .. })
        ));

        let at_edge = Vec2::new(tab1_center.x, desc.rect.max().y + TAB_TEAR_OFF_THRESHOLD);
        assert_eq!(
            desc.handle_pointer_move(&mut state, at_edge, win_bounds),
            None
        );
        assert!(state.dragging.is_some_and(|d| !d.detached));

        let crossed = Vec2::new(
            tab1_center.x,
            desc.rect.max().y + TAB_TEAR_OFF_THRESHOLD + 0.5,
        );
        assert_eq!(
            desc.handle_pointer_move(&mut state, crossed, win_bounds),
            Some(TabViewEvent::TearOffThresholdCrossed {
                id: desc.items[1].id,
                index: 1,
                pos_logical: crossed,
            })
        );
        assert!(state.dragging.is_some_and(|d| d.detached));

        let further = Vec2::new(tab1_center.x + 12.0, crossed.y + 24.0);
        assert_eq!(
            desc.handle_pointer_move(&mut state, further, win_bounds),
            None
        );

        assert_eq!(
            desc.handle_pointer_move(&mut state, tab1_center, win_bounds),
            None
        );
        assert!(state.dragging.is_some_and(|d| !d.detached));
        assert_eq!(
            desc.handle_pointer_move(&mut state, crossed, win_bounds),
            Some(TabViewEvent::TearOffThresholdCrossed {
                id: desc.items[1].id,
                index: 1,
                pos_logical: crossed,
            })
        );

        assert_eq!(
            desc.handle_pointer_release(&mut state, crossed, (0, 0), Some((800, 600)), 1.0),
            Some(TabViewEvent::TearOffRequested {
                id: desc.items[1].id,
                index: 1,
                screen_pos: [crossed.x.round() as i32, crossed.y.round() as i32],
            })
        );
    }

    #[test]
    fn tabs_infer_transition_derives_horizontal_direction() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 480.0, TAB_STRIP_HEIGHT),
            &["Alpha", "Beta", "Gamma"],
        );
        assert_eq!(
            desc.infer_transition(None, 0),
            crate::frame::NavigationTransitionInfo::Entrance
        );
        assert_eq!(
            desc.infer_transition(Some(1), 1),
            crate::frame::NavigationTransitionInfo::Suppress
        );
        assert_eq!(
            desc.infer_transition(Some(0), 2),
            crate::frame::NavigationTransitionInfo::SlideFromRight
        );
        assert_eq!(
            desc.infer_transition(Some(2), 1),
            crate::frame::NavigationTransitionInfo::SlideFromLeft
        );
        assert_eq!(
            desc.infer_transition_by_id(Some(1), 3),
            crate::frame::NavigationTransitionInfo::SlideFromRight
        );
        assert_eq!(
            desc.infer_transition_by_id(Some(3), 1),
            crate::frame::NavigationTransitionInfo::SlideFromLeft
        );
        assert_eq!(
            desc.infer_transition_by_id(None, 1),
            crate::frame::NavigationTransitionInfo::Entrance
        );
    }

    #[test]
    fn tabs_state_respects_motion_policy_speed_and_reduced_motion() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 480.0, TAB_STRIP_HEIGHT),
            &["First", "Second", "Third"],
        );
        let mut normal = TabsState::new(0);
        normal.sync(&desc);
        normal.activate(&desc, 2);
        normal.sync(&desc);

        let mut fast = TabsState::new(0);
        fast.sync(&desc);
        fast.activate(&desc, 2);
        fast.sync(&desc);

        assert!(normal.advance_with_policy(0.016, unbound_anim::MotionPolicy::normal()));
        let _ = fast.advance_with_policy(0.016, unbound_anim::MotionPolicy::new(false, 2.0));
        assert!(
            fast.indicator_x.value > normal.indicator_x.value,
            "2x speed_scale must advance indicator further in the same dt"
        );

        let mut reduced = TabsState::new(0);
        reduced.sync(&desc);
        reduced.activate(&desc, 2);
        reduced.sync(&desc);
        assert!(reduced.is_animating());
        assert!(!reduced.advance_with_policy(0.001, unbound_anim::MotionPolicy::reduced()));
        assert!(!reduced.is_animating());
        assert_eq!(reduced.indicator_x.value, reduced.indicator_target(&desc).0);
    }

    #[test]
    fn tabs_desc_stable_id_anchor_node_and_clipped_rect_queries() {
        let std_desc = TabsDesc::new(Rect::new(10.0, 20.0, 300.0, 36.0), &[])
            .with_tab_width(140.0)
            .with_items(vec![
                TabItem::new(101, "Alpha"),
                TabItem::new(202, "Beta"),
                TabItem::new(303, "Gamma"),
            ]);
        let tabs_key = 0xCAFE_BABEu64;
        assert_eq!(std_desc.tab_index_by_id(202), Some(1));
        assert_eq!(std_desc.tab_index_by_id(999), None);
        assert_eq!(
            std_desc.tab_anchor_node(tabs_key, 202),
            Some(tab_item_node(tabs_key, 1))
        );
        assert_eq!(std_desc.tab_anchor_node(tabs_key, 999), None);

        let gamma_clipped = std_desc
            .tab_anchor_rect(303, 0.0)
            .expect("partially visible tab");
        assert!((gamma_clipped.origin.x - 290.0).abs() < 1e-4);
        assert!((gamma_clipped.size.x - 20.0).abs() < 1e-4);
        assert!((gamma_clipped.origin.y - 20.0).abs() < 1e-4);
        assert!((gamma_clipped.size.y - 36.0).abs() < 1e-4);

        assert_eq!(std_desc.tab_anchor_rect(101, 160.0), None);

        let reordered = TabsDesc::new(Rect::new(10.0, 20.0, 300.0, 36.0), &[])
            .with_tab_width(140.0)
            .with_items(vec![
                TabItem::new(303, "Gamma"),
                TabItem::new(101, "Alpha"),
                TabItem::new(202, "Beta"),
            ]);
        assert_eq!(
            reordered.tab_anchor_node(tabs_key, 303),
            Some(tab_item_node(tabs_key, 0))
        );
        assert_eq!(
            reordered.tab_anchor_rect(303, 0.0),
            Some(Rect::new(10.0, 20.0, 140.0, 36.0))
        );

        let shell_desc = TabsDesc::new(Rect::new(0.0, 0.0, 260.0, TAB_STRIP_HEIGHT), &[])
            .with_style(TabViewStyle::ShellChrome)
            .with_addable(true)
            .with_tab_width(120.0)
            .with_items(vec![
                TabItem::new(11, "One"),
                TabItem::new(22, "Two"),
                TabItem::new(33, "Three"),
            ]);
        assert_eq!(
            shell_desc.tab_anchor_node(tabs_key, 11),
            Some(tab_item_node(tabs_key, 0))
        );
        let one_rect = shell_desc
            .tab_anchor_rect(11, 0.0)
            .expect("first shell tab");
        assert!((one_rect.origin.x - TAB_SHELL_LEFT_INSET).abs() < 1e-4);
        assert!((one_rect.origin.y - TAB_SHELL_TOP_INSET).abs() < 1e-4);
        assert!((one_rect.size.y - TAB_SHELL_ITEM_HEIGHT).abs() < 1e-4);
        assert_eq!(shell_desc.tab_anchor_rect(33, 0.0), None);
    }

    #[test]
    fn shell_chrome_detached_mode_closes_bottom_line_and_removes_concave_flares() {
        let attached_desc = shell_desc(600.0, 3);
        assert!(
            !attached_desc.shell_detached_chrome,
            "ShellChrome must default to attached mode for backward compatibility"
        );
        let detached_desc = attached_desc.clone().with_shell_detached_chrome(true);
        let state = TabsState::new(1);

        assert!(!attached_desc.shell_bottom_divider);
        assert!(!detached_desc.shell_bottom_divider);
        let attached_strip = emit_tabs_strip(&attached_desc, &state, TabsTokens::shell_chrome());
        let detached_strip =
            emit_tabs_strip(&detached_desc, &state, TabsTokens::for_desc(&detached_desc));
        assert_eq!(attached_strip.primitives.len(), 3);
        assert_eq!(detached_strip.primitives.len(), 3);
        assert_eq!(attached_strip.primitives[1].opacity(), 0.0);
        assert_eq!(attached_strip.primitives[2].opacity(), 0.0);
        assert_eq!(
            detached_strip.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(detached_strip.primitives[1].opacity(), 0.0);
        assert_eq!(detached_strip.primitives[2].opacity(), 0.0);

        let divided_detached = detached_desc.clone().with_shell_bottom_divider(true);
        let divided_detached_strip = emit_tabs_strip(
            &divided_detached,
            &state,
            TabsTokens::for_desc(&divided_detached),
        );
        assert_eq!(divided_detached_strip.primitives.len(), 3);
        let closed_line = divided_detached_strip.primitives[1];
        assert_eq!(closed_line.prim_type(), PrimType::Line);
        assert_eq!(closed_line.local_pos[0], divided_detached.rect.origin.x);
        assert_eq!(closed_line.local_pos[1], divided_detached.rect.max().y - 1.0);
        assert_eq!(closed_line.size[0], divided_detached.rect.size.x);
        assert_eq!(closed_line.size[1], 1.0);
        assert_eq!(closed_line.opacity(), 1.0);
        assert_eq!(divided_detached_strip.primitives[2].size[0], 0.0);
        assert_eq!(divided_detached_strip.primitives[2].opacity(), 0.0);

        let attached_tab = emit_tab(
            &attached_desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::shell_chrome(),
        );
        let detached_tab = emit_tab(
            &detached_desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::for_desc(&detached_desc),
        );
        assert_eq!(attached_tab.primitives.len(), detached_tab.primitives.len());
        let tab_rect = detached_desc.tab_rect(1, 0.0);
        assert!(
            tab_rect.max().y <= detached_desc.rect.max().y - 1.0,
            "detached tab card must float above the closed 1px bottom divider"
        );
        assert_eq!(
            detached_tab.primitives[0].radii(),
            [TAB_SHELL_CORNER_RADIUS; 4]
        );
        assert_eq!(
            detached_tab.primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_RAISED.raw())
        );
        assert_eq!(
            detached_tab.primitives[5].prim_type(),
            PrimType::ConcaveCorner
        );
        assert_eq!(
            detached_tab.primitives[6].prim_type(),
            PrimType::ConcaveCorner
        );
        assert_eq!(detached_tab.primitives[5].opacity(), 0.0);
        assert_eq!(detached_tab.primitives[6].opacity(), 0.0);
        assert_eq!(
            detached_tab.primitives[5].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            detached_tab.primitives[6].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );

        let fallback_tab = emit_tab(
            &detached_desc,
            &state,
            1,
            ControlState::default(),
            &[],
            TabsTokens::shell_chrome(),
        );
        assert_eq!(
            fallback_tab.primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_RAISED.raw())
        );
    }

    #[test]
    fn shell_chrome_detached_mode_keeps_24_state_stable_shape_and_hit_interactions() {
        let desc = shell_desc(600.0, 3).with_shell_detached_chrome(true);
        let tokens = TabsTokens::for_desc(&desc);

        let mut counts = Vec::with_capacity(24);
        for active_idx in [0usize, 1usize] {
            let state = TabsState::new(active_idx);
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        let ctrl = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected: active_idx == 0,
                        };
                        let out = emit_tab(&desc, &state, 0, ctrl, &[], tokens);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");

        let mut state = TabsState::new(0);
        let close_rect = desc.close_rect(1, 0.0).expect("detached tab 1 close rect");
        assert_eq!(
            desc.handle_left_click(&mut state, close_rect.center()),
            Some(TabViewEvent::CloseRequested { id: 2, index: 1 })
        );
        assert_eq!(state.active, 0);

        let label_center = desc.label_rect(1, 0.0).center();
        assert_eq!(
            desc.handle_left_click(&mut state, label_center),
            Some(TabViewEvent::Selected { id: 2, index: 1 })
        );
        assert_eq!(state.active, 1);

        let add_rect = desc.add_rect().expect("detached add rect");
        assert!(
            add_rect.max().y <= desc.rect.max().y - 1.0,
            "detached add button must align above the closed 1px bottom divider"
        );
        assert_eq!(
            desc.handle_left_click(&mut state, add_rect.center()),
            Some(TabViewEvent::AddClicked)
        );

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::ergonomics::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let full = emit_tabs_with_control_states(
            77,
            &desc,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            ControlState::default(),
        );
        let fallback_hit = full
            .hit
            .expect("detached ShellChrome must keep contracted fallback hit");
        assert!(
            (fallback_hit.bounds.max().x - add_rect.max().x).abs() < 1e-3,
            "detached fallback hit right edge must stop at add button right edge"
        );
        assert!(
            full.primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::SURFACE_RAISED.raw())),
            "emit_tabs_with_control_states must paint detached active tab with SURFACE_RAISED"
        );
    }

    #[test]
    fn tab_strip_actions_emit_full_4px_radii_breathing_gap_and_dispatch_action_clicked() {
        use crate::ergonomics::TextCtx;

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let tabs_key = 7777u64;
        const PANEL_ACTION_ID: u64 = 501;
        const LIST_ACTION_ID: u64 = 502;

        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 640.0, TAB_STRIP_HEIGHT),
            &["Home", "Docs"],
        )
        .with_style(TabViewStyle::ShellChrome)
        .with_leading_actions(vec![TabStripAction::fluent_icon_button(
            LIST_ACTION_ID,
            FluentIcon::ChevronDown,
            "Toggle sidebar",
        )])
        .with_trailing_actions(vec![
            TabStripAction::new_tab(),
            TabStripAction::Separator,
            TabStripAction::tab_list_dropdown("New tab options"),
            TabStripAction::fluent_icon_button(
                PANEL_ACTION_ID,
                FluentIcon::PanelLeft,
                "Split view",
            ),
        ]);

        let state = TabsState::new(0);
        let out = emit_tabs_with_action_control_states(
            tabs_key,
            &desc,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );

        let add_r = desc.add_rect().expect("add rect");
        let drop_r = desc.add_dropdown_rect().expect("dropdown rect");
        let panel_r = desc
            .action_rect_scrolled(PANEL_ACTION_ID, 0.0)
            .expect("panel action rect");
        let list_r = desc
            .action_rect_scrolled(LIST_ACTION_ID, 0.0)
            .expect("leading action rect");

        assert_eq!(
            drop_r.origin.x - add_r.max().x,
            TAB_ADD_SPLIT_DIVIDER_GAP * 2.0 + TAB_ADD_SPLIT_DIVIDER_W
        );
        assert!(panel_r.origin.x > drop_r.max().x);
        assert!(list_r.max().x < desc.tab_rect(0, 0.0).origin.x);

        let leading_key = tab_leading_action_node(tabs_key, LIST_ACTION_ID);
        let trailing_key = tab_trailing_action_node(tabs_key, PANEL_ACTION_ID);
        for key in [
            leading_key,
            tab_add_node(tabs_key),
            tab_add_dropdown_node(tabs_key),
            trailing_key,
        ] {
            let hit = out
                .sub_hits
                .iter()
                .find(|h| h.node == key)
                .expect("registered action sub_hit");
            assert_eq!(
                hit.shape,
                Shape::Rounded {
                    radii: [TAB_STRIP_ACTION_RADIUS; 4],
                    corner_n: 2.0,
                }
            );
        }

        let mut click_state = TabsState::new(0);
        assert_eq!(
            desc.handle_left_click(&mut click_state, list_r.center()),
            Some(TabViewEvent::ActionClicked {
                id: LIST_ACTION_ID,
                anchor: list_r,
            })
        );
        assert_eq!(
            desc.handle_left_click(&mut click_state, panel_r.center()),
            Some(TabViewEvent::ActionClicked {
                id: PANEL_ACTION_ID,
                anchor: panel_r,
            })
        );
    }

    #[test]
    fn shell_chrome_compact_36px_preserves_4px_top_inset_and_48px_zero_regression() {
        let standard_48 = TabsDesc::new(Rect::new(0.0, 0.0, 600.0, 48.0), &["One", "Two"])
            .with_style(TabViewStyle::ShellChrome);
        let tab48 = standard_48.tab_rect(0, 0.0);
        assert!((tab48.origin.x - 8.0).abs() < 1e-4);
        assert!((tab48.origin.y - 10.0).abs() < 1e-4);
        assert!((tab48.size.y - 38.0).abs() < 1e-4);

        let compact_36 = TabsDesc::new(Rect::new(0.0, 0.0, 600.0, 36.0), &["Elements", "Console"])
            .with_style(TabViewStyle::ShellChrome);
        let tab36 = compact_36.tab_rect(0, 0.0);
        assert!((tab36.origin.x - 8.0).abs() < 1e-4);
        assert!((tab36.origin.y - 4.0).abs() < 1e-4);
        assert!((tab36.size.y - 32.0).abs() < 1e-4);
    }

    #[test]
    fn standard_tabs_indicator_z_exceeds_tab_surface_and_close_has_4px_hover_pressed_box() {
        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 480.0, 36.0), &["One", "Two"]);
        let mut state = TabsState::new(0);
        state.snap(&desc);
        let tokens = TabsTokens::standard();

        let strip = emit_tabs_strip(&desc, &state, tokens);
        assert_eq!(strip.primitives.len(), 3);
        let indicator = strip.primitives[2];
        assert_eq!(indicator.fill_token_or_uv, u32::from(tokens.indicator.raw()));

        let active_tab = emit_tab(&desc, &state, 0, ControlState::default(), &[], tokens);
        let tab_bg = active_tab.primitives[0];
        assert!(
            indicator.depth_u16() > tab_bg.depth_u16(),
            "Standard indicator z ({}) must exceed active tab surface z ({})",
            indicator.depth_u16(),
            tab_bg.depth_u16()
        );

        let idle_close = emit_tab_close(77, &desc, &state, 0, ControlState::default(), tokens);
        let hover_close = emit_tab_close(
            77,
            &desc,
            &state,
            0,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            tokens,
        );
        let pressed_close = emit_tab_close(
            77,
            &desc,
            &state,
            0,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            tokens,
        );
        assert_eq!(idle_close.primitives.len(), 3);
        assert_eq!(hover_close.primitives.len(), 3);
        assert_eq!(pressed_close.primitives.len(), 3);
        assert_eq!(idle_close.primitives[0].radii(), [4.0; 4]);
        assert_eq!(
            idle_close.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            hover_close.primitives[0].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert_eq!(
            pressed_close.primitives[0].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );
    }

    #[test]
    fn standard_tabs_align_left_with_icon_or_close_and_center_when_text_only() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::ergonomics::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut text_only =
            TabsDesc::new(Rect::new(0.0, 0.0, 240.0, 36.0), &["A"]).with_tab_width(240.0);
        text_only.closable = false;
        let state = TabsState::new(0);
        let label_r_plain = text_only.label_rect(0, 0.0);
        let out_plain = emit_tabs_with_action_control_states(
            10,
            &text_only,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        let plain_glyph_x = out_plain
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            plain_glyph_x > label_r_plain.origin.x + 60.0,
            "text-only Standard tab must stay centered, got x={plain_glyph_x} in {label_r_plain:?}"
        );

        let mut closable =
            TabsDesc::new(Rect::new(0.0, 0.0, 240.0, 36.0), &["A"]).with_tab_width(240.0);
        closable.closable = true;
        let label_r_close = closable.label_rect(0, 0.0);
        let out_close = emit_tabs_with_action_control_states(
            11,
            &closable,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        let close_glyph_x = out_close
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            (close_glyph_x - label_r_close.origin.x).abs() < 16.0,
            "closable Standard tab must left-align, got x={close_glyph_x} vs left={}",
            label_r_close.origin.x
        );

        let mut with_icon =
            TabsDesc::new(Rect::new(0.0, 0.0, 240.0, 36.0), &["A"]).with_tab_width(240.0);
        with_icon.closable = false;
        with_icon.items[0].icon = Some(FluentIcon::Home);
        with_icon.items[0].closable = false;
        let label_r_icon = with_icon.label_rect(0, 0.0);
        let out_icon = emit_tabs_with_action_control_states(
            12,
            &with_icon,
            &state,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        let icon_glyph_x = out_icon
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            (icon_glyph_x - label_r_icon.origin.x).abs() < 16.0,
            "icon Standard tab must left-align, got x={icon_glyph_x} vs left={}",
            label_r_icon.origin.x
        );
    }

    #[test]
    fn shell_chrome_tab_list_button_and_overflow_scroll_buttons_work_and_keep_stable_shape() {
        let titles: Vec<String> = (1..=12).map(|i| format!("Tab {i}")).collect();
        let title_refs: Vec<&str> = titles.iter().map(String::as_str).collect();
        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 520.0, 48.0), &title_refs)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
            .with_addable(true)
            .with_add_dropdown(true)
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);

        let list_r = desc
            .tab_list_button_rect()
            .expect("tab_list_button_rect must exist when show_tab_list_button is true");
        assert_eq!(list_r.size.x, TAB_LIST_BUTTON_WIDTH);
        assert!(
            desc.overflow_scroll_buttons_active(),
            "12 tabs in 520px must activate overflow scroll buttons"
        );
        let left_r = desc
            .scroll_left_button_rect()
            .expect("scroll_left_button_rect must exist on overflow");
        let right_r = desc
            .scroll_right_button_rect()
            .expect("scroll_right_button_rect must exist on overflow");
        assert_eq!(left_r.size.x, TAB_SCROLL_BUTTON_WIDTH);
        assert_eq!(right_r.size.x, TAB_SCROLL_BUTTON_WIDTH);
        assert!(list_r.max().x < left_r.origin.x);
        assert!(left_r.max().x < right_r.origin.x);

        let k_list = tab_list_dropdown_node(77);
        let k_left = tab_scroll_left_node(77);
        let k_right = tab_scroll_right_node(77);
        assert_ne!(k_list, k_left);
        assert_ne!(k_list, k_right);
        assert_ne!(k_left, k_right);
        assert_ne!(k_list, tab_add_dropdown_node(77));

        let mut st = TabsState::new(0);
        assert_eq!(
            desc.handle_left_click(&mut st, list_r.center()),
            Some(TabViewEvent::TabListDropdownClicked { anchor: list_r })
        );
        assert_eq!(desc.handle_left_click(&mut st, left_r.center()), None);
        assert_eq!(st.scroll_x, 0.0);

        assert_eq!(
            desc.handle_left_click(&mut st, right_r.center()),
            Some(TabViewEvent::ScrollRightClicked)
        );
        assert!(st.scroll_x > 0.0, "right scroll button must advance scroll_x");
        let after_right = st.scroll_x;

        assert_eq!(
            desc.handle_left_click(&mut st, left_r.center()),
            Some(TabViewEvent::ScrollLeftClicked)
        );
        assert!(
            st.scroll_x < after_right,
            "left scroll button must decrease scroll_x"
        );

        let short_desc = TabsDesc::new(Rect::new(0.0, 0.0, 600.0, 48.0), &["Home", "Docs"])
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);
        assert!(short_desc.tab_list_button_rect().is_some());
        assert!(!short_desc.overflow_scroll_buttons_active());
        assert!(short_desc.scroll_left_button_rect().is_none());
        assert!(short_desc.scroll_right_button_rect().is_none());

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::ergonomics::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let st_start = TabsState::new(0);
        let out_start = emit_tabs_with_action_control_states(
            77,
            &desc,
            &st_start,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        let mut st_mid = TabsState::new(0);
        st_mid.scroll_by(&desc, desc.scroll_step());
        let out_mid = emit_tabs_with_action_control_states(
            77,
            &desc,
            &st_mid,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |_| ControlState::default(),
        );
        assert!(out_start.sub_hits.iter().any(|c| c.node == k_list));
        assert!(!out_start.sub_hits.iter().any(|c| c.node == k_left));
        assert!(out_start.sub_hits.iter().any(|c| c.node == k_right));
        assert!(out_mid.sub_hits.iter().any(|c| c.node == k_left));
        let out_hovered = emit_tabs_with_action_control_states(
            77,
            &desc,
            &st_start,
            &mut text_ctx,
            |_| ControlState::default(),
            |_| ControlState::default(),
            |k| ControlState {
                phase: if k == k_list {
                    crate::PointerPhase::Pressed
                } else if k == k_right {
                    crate::PointerPhase::Hovered
                } else {
                    crate::PointerPhase::default()
                },
                focused: k == k_list,
                focus_visible: k == k_list,
                ..ControlState::default()
            },
        );
        assert_eq!(
            out_start.primitives.len(),
            out_hovered.primitives.len(),
            "tab strip action buttons must keep stable primitive count across hover/press/disabled states"
        );
    }

    #[test]
    fn reduce_pointer_down_and_move_respect_left_dropdown_and_scroll_buttons() {
        let desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 600.0, 48.0),
            &["Alpha", "Beta", "Gamma"],
        )
        .with_style(TabViewStyle::ShellChrome)
        .with_width_mode(TabWidthMode::adaptive_default())
        .with_addable(true)
        .with_show_tab_list_button(true);

        let list_r = desc
            .tab_list_button_rect()
            .expect("tab_list_button_rect must exist");
        let tab0_r = desc.tab_rect(0, 0.0);
        let tab1_r = desc.tab_rect(1, 0.0);
        let ctx = WidgetReduceCtx::new(77);

        assert_eq!(desc.hit_test_tab(0.0, list_r.center()), None);
        assert!(desc.hit_test_non_tab_control(0.0, list_r.center()));

        let mut st = TabsState::new(1);
        let outcome = desc.reduce(
            &mut st,
            desc.rect,
            &WidgetInputEvent::PointerDown {
                pos: list_r.center(),
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &ctx,
        );
        assert!(outcome.is_consumed());
        assert_eq!(outcome.intent, None);
        assert_eq!(st.active_index(&desc), 1);

        let sel0 = desc.reduce(
            &mut st,
            desc.rect,
            &WidgetInputEvent::PointerDown {
                pos: tab0_r.center(),
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &ctx,
        );
        assert_eq!(sel0.intent, Some(WidgetIntent::SelectIndex(0)));
        assert_eq!(st.active_index(&desc), 0);

        let sel1 = desc.reduce(
            &mut st,
            desc.rect,
            &WidgetInputEvent::PointerDown {
                pos: tab1_r.center(),
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &ctx,
        );
        assert_eq!(sel1.intent, Some(WidgetIntent::SelectIndex(1)));
        assert_eq!(st.active_index(&desc), 1);

        let titles: Vec<String> = (1..=12).map(|i| format!("Tab {i}")).collect();
        let title_refs: Vec<&str> = titles.iter().map(String::as_str).collect();
        let overflow_desc = TabsDesc::new(Rect::new(0.0, 0.0, 520.0, 48.0), &title_refs)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
            .with_addable(true)
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);
        let left_r = overflow_desc
            .scroll_left_button_rect()
            .expect("scroll_left_button_rect must exist");
        let right_r = overflow_desc
            .scroll_right_button_rect()
            .expect("scroll_right_button_rect must exist");
        let mut overflow_st = TabsState::new(2);
        for pos in [left_r.center(), right_r.center()] {
            let out = overflow_desc.reduce(
                &mut overflow_st,
                overflow_desc.rect,
                &WidgetInputEvent::PointerDown {
                    pos,
                    button: unbound_input::PointerButton::Left,
                    click_count: 1,
                    shift: false,
                },
                &ctx,
            );
            assert!(out.is_consumed());
            assert_eq!(out.intent, None);
            assert_eq!(overflow_st.active_index(&overflow_desc), 2);
        }

        let mut drag_st = TabsState::new(0);
        let press_pos = Vec2::new(tab0_r.origin.x + 8.0, tab0_r.center().y);
        assert!(matches!(
            desc.handle_pointer_press(&mut drag_st, press_pos),
            Some(TabViewEvent::Selected { index: 0, .. })
        ));
        let stay_pos = Vec2::new(tab0_r.max().x - 6.0, tab0_r.center().y);
        assert_eq!(desc.handle_pointer_move(&mut drag_st, stay_pos, None), None);
        assert_eq!(drag_st.active_index(&desc), 0);
    }

    #[test]
    fn ideal_width_and_tab_sizing_match_rendered_tab_width_without_squeeze() {
        let items = vec![
            TabItem::new(1, "Alpha"),
            TabItem::new(2, "Beta"),
            TabItem::new(3, "Gamma"),
        ];

        let adaptive_sizing = TabSizingSettings::default();
        let mut adaptive = TabsDesc::new(Rect::ZERO, &[])
            .with_items(items.clone())
            .with_style(TabViewStyle::ShellChrome)
            .with_tab_sizing(adaptive_sizing)
            .with_addable(true)
            .with_add_dropdown(true)
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);
        assert!((adaptive.chrome_overhead_width() - 99.0).abs() < 1e-4);
        let ideal_adaptive = adaptive.ideal_width();
        assert!((ideal_adaptive - (99.0 + 3.0 * TAB_MAX_WIDTH)).abs() < 1e-4);
        adaptive.rect = Rect::new(0.0, 0.0, ideal_adaptive, TAB_STRIP_HEIGHT);
        assert!((adaptive.effective_tab_width() - TAB_MAX_WIDTH).abs() < 1e-4);
        assert!(!adaptive.overflow_scroll_buttons_active());

        let fixed_sizing = TabSizingSettings {
            mode: TabWidthModePreference::Fixed,
            fixed_width: 168.0,
            min_width: 120.0,
            max_width: 200.0,
        };
        let mut fixed = TabsDesc::new(Rect::ZERO, &[])
            .with_items(items)
            .with_style(TabViewStyle::ShellChrome)
            .with_tab_sizing(fixed_sizing)
            .with_addable(true)
            .with_add_dropdown(true)
            .with_show_tab_list_button(true)
            .with_overflow_scroll_buttons(true);
        let ideal_fixed = fixed.ideal_width();
        assert!((ideal_fixed - (99.0 + 3.0 * 168.0)).abs() < 1e-4);
        fixed.rect = Rect::new(0.0, 0.0, ideal_fixed, TAB_STRIP_HEIGHT);
        assert!((fixed.effective_tab_width() - 168.0).abs() < 1e-4);
        assert!(!fixed.overflow_scroll_buttons_active());
    }

    #[test]
    fn reorder_sync_animates_displaced_tabs_and_shifts_emitted_geometry() {
        let mut desc = TabsDesc::new(
            Rect::new(0.0, 0.0, 600.0, TAB_STRIP_HEIGHT),
            &["Alpha", "Beta", "Gamma"],
        );
        let mut st = TabsState::new(0);
        st.sync(&desc);
        assert!(!st.is_animating());

        desc.items.swap(1, 2);
        st.sync(&desc);
        assert!(st.is_animating());
        let dx_1 = st.tab_visual_offset_x(&desc, 1);
        let dx_2 = st.tab_visual_offset_x(&desc, 2);
        assert!(dx_1 > 10.0, "expected positive FLIP offset for tab moved left, got {dx_1}");
        assert!(dx_2 < -10.0, "expected negative FLIP offset for tab moved right, got {dx_2}");

        let base_rect_1 = desc.tab_rect(1, st.scroll_x);
        let tab_out = emit_tab(&desc, &st, 1, ControlState::default(), &[], TabsTokens::for_desc(&desc));
        let emitted_x = tab_out.hit.expect("tab hit").bounds.origin.x;
        assert!((emitted_x - (base_rect_1.origin.x + dx_1)).abs() < 0.05);

        let base_close_1 = desc.close_rect(1, st.scroll_x).expect("close rect");
        let close_out = emit_tab_close(99, &desc, &st, 1, ControlState::default(), TabsTokens::for_desc(&desc));
        let emitted_close_x = close_out.hit.expect("close hit").bounds.origin.x;
        assert!((emitted_close_x - (base_close_1.origin.x + dx_1)).abs() < 0.05);

        for _ in 0..120 {
            st.advance(1.0 / 60.0);
        }
        assert!(!st.is_animating());
        assert_eq!(st.tab_visual_offset_x(&desc, 1), 0.0);
        assert_eq!(st.tab_visual_offset_x(&desc, 2), 0.0);

        st.set_motion_policy(MotionPolicy::reduced());
        desc.items.swap(1, 2);
        st.sync(&desc);
        assert!(!st.is_animating());
        assert_eq!(st.tab_visual_offset_x(&desc, 1), 0.0);
    }
}
