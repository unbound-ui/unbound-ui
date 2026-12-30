
use std::ops::Deref;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CursorKind, FocusId, FocusNode, FocusScope, HitRegion, KeyChord, KeyName, ScopeId,
    TextInputMode,
};
use unbound_math::{Rect, Vec2};
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher, build_highlight_spans};
use unbound_text::{GlyphQuad, SpanColor, TextSpan, TextStyle};
use unbound_theme::{SurfaceOverride, Token};

use crate::elided_text::{ELLIPSIS, ElideMode, elide_text_with_measure};
use crate::icon_renderer::IconDrawCommand;
use crate::input_dropdown::{
    INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT, INPUT_DROPDOWN_FOOTER_HEIGHT,
    INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE, InputDropdownFooter, compute_input_dropdown_footer_height,
    compute_shortcut_popover_rect, emit_input_dropdown_footer_and_popover_with_shaper,
    emit_input_dropdown_row_highlight_with_indicator, input_dropdown_keyboard_node,
    input_dropdown_shortcut_popover_key,
};
use crate::overlay::{ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW, NestedHoverPopoverState};
use crate::primitive::{glyphs as emit_glyphs, glyphs_with_opacity, outlined, surface};
use crate::rich_text_line::RichTextLineDesc;
use crate::search_box::{
    CompletionMode, ResolvedSearchItem, SearchBoxDesc, SearchBoxEvent, SearchBoxKey, SearchBoxMode,
    SearchBoxState, SearchHistoryEntry, SearchItem, SearchSelectionMode, SearchSource,
    build_search_row_rich_text, reduce_search_box,
};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::shell::{
    WidgetIcon, icon_motion_action, icon_motion_state_morph, push_icon_badge_command,
    push_widget_icon_command, push_widget_icon_command_with_opacity,
};
use crate::surface_chrome::SurfaceChrome;
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, TextInputOutcome, TextInputVisual,
    floor_boundary, focus_underline, reduce_text_input,
};
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_anim::{EnterDelayToken, IconMotionOverride};

const LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

pub const ADDRESS_BAR_HEIGHT: f32 = 36.0;
pub const ADDRESS_BAR_FONT_SIZE: f32 = unbound_theme::typography::font_size::BODY;
const NAV_BUTTON_WIDTH: f32 = 34.0;
const NAV_BUTTON_HEIGHT: f32 = 32.0;
const NAV_BUTTON_GAP: f32 = 5.0;
const NAV_TO_ADDRESS_GAP: f32 = 10.0;
const SECTION_GAP: f32 = 8.0;
const BAR_RADIUS: f32 = 4.0;
const PILL_BAR_RADIUS: f32 = 6.0;
const INNER_RADIUS: f32 = 4.0;
const ROOT_ICON_SIZE: f32 = 16.0;
const MIN_EDIT_TRIGGER_WIDTH: f32 = 36.0;
const OVERFLOW_BUTTON_WIDTH: f32 = 24.0;
const ROOT_CHEVRON_WIDTH: f32 = 14.0;
const CHEVRON_WIDTH: f32 = 18.0;
const DEFAULT_ADDRESS_BAR_Z: u16 = 450;
const SEARCH_COLLAPSE_THRESHOLD: f32 = 420.0;
const EDIT_CLEAR_SIZE: f32 = 22.0;
const DROPDOWN_ROW_HEIGHT: f32 = 32.0;
const DROPDOWN_PADDING: f32 = 4.0;
const DROPDOWN_GAP: f32 = 4.0;
const DROPDOWN_FALLBACK_HISTORY_ITEMS: usize = 32;
const BREADCRUMB_DROPDOWN_MIN_WIDTH: f32 = 220.0;
const BREADCRUMB_DROPDOWN_MAX_WIDTH: f32 = 300.0;
const BREADCRUMB_DROPDOWN_SEARCH_HEIGHT: f32 = 30.0;
const BREADCRUMB_DROPDOWN_SEARCH_GAP: f32 = 4.0;
const BREADCRUMB_DROPDOWN_SEARCH_PLACEHOLDER: &str = "Filter folders...";
const BREADCRUMB_DROPDOWN_NO_MATCH_LABEL: &str = "No matches";
const SEGMENT_TRAILING_ICON_SIZE: f32 = 12.0;
const SEGMENT_TRAILING_ICON_GAP: f32 = 4.0;
const DROPDOWN_ICON_SIZE: f32 = 16.0;
const DROPDOWN_ICON_GAP: f32 = 6.0;
const DROPDOWN_TRAILING_ICON_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PathSegment {
    pub label: String,
    pub path: String,
    pub icon: Option<FluentIcon>,
    pub widget_icon: WidgetIcon,
    pub has_subfolders: bool,
    pub opacity: f32,
    pub trailing_icon: Option<(FluentIcon, Option<Token>)>,
    pub icon_badge: Option<(FluentIcon, Option<Token>)>,
    pub border_highlight: Option<Token>,
    pub tint_fill: Option<Token>,
}

impl PathSegment {
    #[must_use]
    pub fn new(label: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            path: path.into(),
            icon: None,
            widget_icon: WidgetIcon::None,
            has_subfolders: true,
            opacity: 1.0,
            trailing_icon: None,
            icon_badge: None,
            border_highlight: None,
            tint_fill: None,
        }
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
    pub fn with_subfolders(mut self, has_subfolders: bool) -> Self {
        self.has_subfolders = has_subfolders;
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    #[must_use]
    pub const fn with_trailing_icon(mut self, icon: Option<(FluentIcon, Option<Token>)>) -> Self {
        self.trailing_icon = icon;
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

    #[must_use]
    pub const fn with_tint_fill(mut self, tint: Option<Token>) -> Self {
        self.tint_fill = tint;
        self
    }
}

impl Deref for PathSegment {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.label
    }
}

impl AsRef<str> for PathSegment {
    fn as_ref(&self) -> &str {
        &self.label
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AddressBarDropdownMode {
    History,
    Completion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BreadcrumbDropdownAnchor {
    Root,
    Segment(usize),
    Overflow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BreadcrumbDropdownItem {
    pub label: String,
    pub path: String,
    pub is_current: bool,
    pub widget_icon: WidgetIcon,
    pub opacity: f32,
    pub icon_badge: Option<(FluentIcon, Option<Token>)>,
    pub trailing_icon: Option<(FluentIcon, Option<Token>)>,
    pub border_highlight: Option<Token>,
    pub tint_fill: Option<Token>,
}

impl BreadcrumbDropdownItem {
    #[must_use]
    pub fn new(label: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            path: path.into(),
            is_current: false,
            widget_icon: WidgetIcon::None,
            opacity: 1.0,
            icon_badge: None,
            trailing_icon: None,
            border_highlight: None,
            tint_fill: None,
        }
    }

    #[must_use]
    pub fn with_current(mut self, is_current: bool) -> Self {
        self.is_current = is_current;
        self
    }

    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = icon;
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
    pub const fn with_trailing_icon(mut self, icon: Option<(FluentIcon, Option<Token>)>) -> Self {
        self.trailing_icon = icon;
        self
    }

    #[must_use]
    pub const fn with_border_highlight(mut self, border: Option<Token>) -> Self {
        self.border_highlight = border;
        self
    }

    #[must_use]
    pub const fn with_tint_fill(mut self, tint: Option<Token>) -> Self {
        self.tint_fill = tint;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedBreadcrumbDropdownItem {
    pub original_index: usize,
    pub item: BreadcrumbDropdownItem,
    pub label_char_ranges: Vec<(usize, usize)>,
    pub score: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddressBarEvent {
    NavigateBack,
    NavigateForward,
    NavigateUp,
    Refresh,
    RootChevronDropdown { anchor_rect: [i32; 4] },
    SegmentClicked { index: usize, path: String },
    SubfolderMenuRequested {
        index: usize,
        path: String,
        anchor_rect: [i32; 4],
    },
    PathSubmitted(String),
    EditCancelled,
    EditCleared,
    HistoryDropdownToggled(bool),
    HistorySelected { index: usize, path: String },
    HistoryDeleted { index: usize, path: String },
    CompletionAccepted(String),
    SearchChanged(String),
    SearchSubmitted(String),
    BreadcrumbDropdownItemSelected {
        anchor: BreadcrumbDropdownAnchor,
        index: usize,
        path: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AddressBarHitKind {
    NavBack,
    NavForward,
    NavUp,
    Refresh,
    RootChevron,
    OverflowButton,
    Segment(usize),
    SegmentChevron(usize),
    EditTrigger,
    EditClear,
    HistoryDropdownButton,
    DropdownItem(usize),
    DropdownHistoryDelete(usize),
    BreadcrumbDropdownItem(usize),
    BreadcrumbDropdownSearchBox,
    SearchBox,
    SearchClear,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentLayout {
    pub index: usize,
    pub label_rect: Rect,
    pub trailing_icon_rect: Option<Rect>,
    pub chevron_rect: Option<Rect>,
}

impl SegmentLayout {
    #[must_use]
    pub fn text_rect(&self) -> Rect {
        if let Some(ti) = self.trailing_icon_rect {
            let right = (ti.origin.x - SEGMENT_TRAILING_ICON_GAP).max(self.label_rect.origin.x);
            Rect::new(
                self.label_rect.origin.x,
                self.label_rect.origin.y,
                (right - self.label_rect.origin.x).max(0.0),
                self.label_rect.height(),
            )
        } else {
            self.label_rect
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropdownRowContentLayout {
    pub icon_rect: Option<Rect>,
    pub text_rect: Rect,
    pub trailing_icon_rect: Option<Rect>,
}

#[must_use]
pub fn compute_dropdown_row_content_layout(
    row_rect: Rect,
    reserve_leading_icon: bool,
    has_trailing_icon: bool,
    has_history_delete: bool,
) -> DropdownRowContentLayout {
    let left_pad = 8.0;
    let (icon_rect, text_left) = if reserve_leading_icon {
        let icon_r = Rect::new(
            row_rect.origin.x + left_pad,
            row_rect.origin.y + (row_rect.height() - DROPDOWN_ICON_SIZE) * 0.5,
            DROPDOWN_ICON_SIZE,
            DROPDOWN_ICON_SIZE,
        );
        (Some(icon_r), icon_r.max().x + DROPDOWN_ICON_GAP)
    } else {
        (None, row_rect.origin.x + left_pad)
    };
    let right_edge = if has_history_delete {
        dropdown_history_delete_rect(row_rect).origin.x - 4.0
    } else {
        row_rect.max().x - 8.0
    };
    let (trailing_icon_rect, text_right) = if has_trailing_icon {
        let ti_r = Rect::new(
            (right_edge - DROPDOWN_TRAILING_ICON_SIZE).max(text_left),
            row_rect.origin.y + (row_rect.height() - DROPDOWN_TRAILING_ICON_SIZE) * 0.5,
            DROPDOWN_TRAILING_ICON_SIZE,
            DROPDOWN_TRAILING_ICON_SIZE,
        );
        (
            Some(ti_r),
            (ti_r.origin.x - DROPDOWN_ICON_GAP).max(text_left),
        )
    } else {
        (None, right_edge)
    };
    let text_rect = Rect::new(
        text_left,
        row_rect.origin.y,
        (text_right - text_left).max(0.0),
        row_rect.height().max(0.0),
    );
    DropdownRowContentLayout {
        icon_rect,
        text_rect,
        trailing_icon_rect,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddressBarLayout {
    pub back_rect: Option<Rect>,
    pub forward_rect: Option<Rect>,
    pub up_rect: Option<Rect>,
    pub refresh_rect: Option<Rect>,
    pub address_rect: Rect,
    pub root_icon_rect: Rect,
    pub root_chevron_rect: Option<Rect>,
    pub overflow_count: usize,
    pub overflow_rect: Option<Rect>,
    pub segments: Vec<SegmentLayout>,
    pub edit_trigger_rect: Rect,
    pub edit_clear_rect: Option<Rect>,
    pub history_dropdown_rect: Option<Rect>,
    pub search_rect: Option<Rect>,
    pub search_collapsed: bool,
    pub search_icon_rect: Option<Rect>,
    pub search_clear_rect: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddressBarDropdownLayout {
    pub mode: AddressBarDropdownMode,
    pub popup_rect: Rect,
    pub chosen_placement: crate::overlay::Placement,
    pub item_rects: Vec<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BreadcrumbDropdownLayout {
    pub anchor: BreadcrumbDropdownAnchor,
    pub popup_rect: Rect,
    pub chosen_placement: crate::overlay::Placement,
    pub scroll_offset: usize,
    pub visible_items: Vec<(usize, Rect)>,
    pub empty_rect: Option<Rect>,
    pub search_box_rect: Option<Rect>,
    pub footer_rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AddressBarChromeStyle {
    #[default]
    BorderlessPill,
    Outlined,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchIconPlacement {
    #[default]
    Right,
    Left,
}

impl AddressBarLayout {
    #[must_use]
    pub fn edit_text_rect(&self, show_clear: bool) -> Rect {
        let left_x = self.root_icon_rect.max().x + 6.0;
        let right_x = if show_clear {
            self.edit_clear_rect
                .map_or(self.address_rect.max().x - 8.0, |cr| cr.origin.x - 4.0)
        } else if let Some(hr) = self.history_dropdown_rect {
            hr.origin.x - 4.0
        } else {
            self.address_rect.max().x - 8.0
        };
        Rect::new(
            left_x,
            self.address_rect.origin.y,
            (right_x - left_x).max(0.0),
            self.address_rect.size.y.max(0.0),
        )
    }

    #[must_use]
    pub fn compute_dropdown_layout(
        &self,
        desc: &AddressBarDesc,
        editing: bool,
        dropdown_open: bool,
    ) -> Option<AddressBarDropdownLayout> {
        let (mode, items) = desc.active_dropdown_items(editing)?;
        self.compute_dropdown_layout_for_count(desc, mode, items.len(), dropdown_open)
    }

    #[must_use]
    pub fn compute_dropdown_layout_for_count(
        &self,
        desc: &AddressBarDesc,
        mode: AddressBarDropdownMode,
        item_count: usize,
        dropdown_open: bool,
    ) -> Option<AddressBarDropdownLayout> {
        if !dropdown_open || self.address_rect.width() <= 0.0 {
            return None;
        }
        if item_count == 0 {
            return None;
        }
        let footer_h = compute_input_dropdown_footer_height(desc.dropdown_footer.as_ref());
        let natural_h = item_count as f32 * DROPDOWN_ROW_HEIGHT + DROPDOWN_PADDING * 2.0 + footer_h;
        let min_h = (DROPDOWN_ROW_HEIGHT * 3.0 + DROPDOWN_PADDING * 2.0 + footer_h).min(natural_h);
        let (popup_rect, chosen_placement) = if let Some(viewport) = desc.viewport {
            let placed = crate::overlay::place_adaptive_popup(
                self.address_rect,
                Vec2::new(self.address_rect.width(), natural_h),
                Vec2::new(self.address_rect.width(), min_h),
                viewport,
                crate::overlay::Placement::BottomStart,
                crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            );
            (placed.rect, placed.chosen_placement)
        } else {
            (
                Rect::new(
                    self.address_rect.origin.x,
                    self.address_rect.max().y + DROPDOWN_GAP,
                    self.address_rect.width(),
                    natural_h,
                ),
                crate::overlay::Placement::BottomStart,
            )
        };
        let visible_count = (((popup_rect.height() - DROPDOWN_PADDING * 2.0 - footer_h)
            / DROPDOWN_ROW_HEIGHT)
            .floor()
            .max(1.0) as usize)
            .min(item_count);
        let row_w = (popup_rect.width() - DROPDOWN_PADDING * 2.0).max(16.0);
        let mut item_rects = Vec::with_capacity(visible_count);
        for idx in 0..visible_count {
            item_rects.push(Rect::new(
                popup_rect.origin.x + DROPDOWN_PADDING,
                popup_rect.origin.y + DROPDOWN_PADDING + idx as f32 * DROPDOWN_ROW_HEIGHT,
                row_w,
                DROPDOWN_ROW_HEIGHT - 2.0,
            ));
        }
        Some(AddressBarDropdownLayout {
            mode,
            popup_rect,
            chosen_placement,
            item_rects,
        })
    }

    #[must_use]
    pub fn compute_breadcrumb_dropdown_layout(
        &self,
        desc: &AddressBarDesc,
        anchor: Option<BreadcrumbDropdownAnchor>,
        scroll_offset: usize,
        editing: bool,
    ) -> Option<BreadcrumbDropdownLayout> {
        self.compute_breadcrumb_dropdown_layout_inner(
            desc,
            anchor,
            scroll_offset,
            editing,
            false,
            None,
        )
    }

    #[must_use]
    pub fn compute_breadcrumb_dropdown_layout_for_state(
        &self,
        desc: &AddressBarDesc,
        state: &AddressBarState,
    ) -> Option<BreadcrumbDropdownLayout> {
        if state.breadcrumb_dropdown_anchor.is_none() || state.editing {
            return None;
        }
        let filtered_indices: Option<Vec<usize>> = if state.is_breadcrumb_dropdown_filtering() {
            Some(
                state
                    .resolve_breadcrumb_dropdown_items(desc)
                    .into_iter()
                    .map(|r| r.original_index)
                    .collect(),
            )
        } else {
            None
        };
        self.compute_breadcrumb_dropdown_layout_inner(
            desc,
            state.breadcrumb_dropdown_anchor,
            state.breadcrumb_dropdown_scroll,
            state.editing,
            state.breadcrumb_dropdown_search_open,
            filtered_indices.as_deref(),
        )
    }

    fn compute_breadcrumb_dropdown_layout_inner(
        &self,
        desc: &AddressBarDesc,
        anchor: Option<BreadcrumbDropdownAnchor>,
        scroll_offset: usize,
        editing: bool,
        search_open: bool,
        filtered_indices: Option<&[usize]>,
    ) -> Option<BreadcrumbDropdownLayout> {
        let anchor = anchor?;
        if editing || self.address_rect.width() <= 0.0 {
            return None;
        }
        let anchor_rect = match anchor {
            BreadcrumbDropdownAnchor::Root => self.root_chevron_rect.unwrap_or(self.root_icon_rect),
            BreadcrumbDropdownAnchor::Overflow => self.overflow_rect.unwrap_or(self.address_rect),
            BreadcrumbDropdownAnchor::Segment(idx) => self
                .segments
                .iter()
                .find(|s| s.index == idx)
                .map(|s| s.chevron_rect.unwrap_or(s.label_rect))
                .unwrap_or(self.address_rect),
        };
        let total = filtered_indices.map_or(desc.breadcrumb_dropdown_items.len(), <[usize]>::len);
        let max_label_w = desc
            .breadcrumb_dropdown_items
            .iter()
            .map(|item| estimate_segment_label_width(&item.label) + 28.0)
            .fold(BREADCRUMB_DROPDOWN_MIN_WIDTH, f32::max);
        let popup_w = max_label_w
            .clamp(BREADCRUMB_DROPDOWN_MIN_WIDTH, BREADCRUMB_DROPDOWN_MAX_WIDTH)
            .min(self.address_rect.width().max(BREADCRUMB_DROPDOWN_MIN_WIDTH));
        let max_x = (desc.rect.max().x - popup_w).max(desc.rect.origin.x);
        let popup_x = anchor_rect.origin.x.clamp(desc.rect.origin.x, max_x);
        let popup_y = self.address_rect.max().y + DROPDOWN_GAP;
        let search_header_h = if search_open {
            BREADCRUMB_DROPDOWN_SEARCH_HEIGHT + BREADCRUMB_DROPDOWN_SEARCH_GAP
        } else {
            0.0
        };
        let footer_h =
            compute_input_dropdown_footer_height(desc.breadcrumb_dropdown_footer.as_ref());

        let place_bdd_rect = |natural_h: f32| -> (Rect, crate::overlay::Placement) {
            if let Some(viewport) = desc.viewport {
                let anchor_box = Rect::new(
                    anchor_rect.origin.x,
                    self.address_rect.origin.y,
                    anchor_rect.width().max(1.0),
                    self.address_rect.height().max(1.0),
                );
                let min_h = (DROPDOWN_ROW_HEIGHT * 3.0
                    + DROPDOWN_PADDING * 2.0
                    + search_header_h
                    + footer_h)
                    .min(natural_h);
                let placed = crate::overlay::place_adaptive_popup(
                    anchor_box,
                    Vec2::new(popup_w, natural_h),
                    Vec2::new(popup_w, min_h),
                    viewport,
                    crate::overlay::Placement::BottomStart,
                    crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
                );
                (placed.rect, placed.chosen_placement)
            } else {
                (
                    Rect::new(popup_x, popup_y, popup_w, natural_h),
                    crate::overlay::Placement::BottomStart,
                )
            }
        };

        let make_footer_rect = |popup_rect: Rect| -> Option<Rect> {
            if footer_h <= 0.0 {
                return None;
            }
            let divider_y = (popup_rect.max().y
                - INPUT_DROPDOWN_FOOTER_HEIGHT
                - INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT)
                .max(popup_rect.origin.y);
            Some(Rect::new(
                popup_rect.origin.x,
                divider_y + INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
                popup_rect.width(),
                INPUT_DROPDOWN_FOOTER_HEIGHT,
            ))
        };

        let row_w = (popup_w - DROPDOWN_PADDING * 2.0).max(16.0);
        if total == 0 {
            let popup_h = DROPDOWN_ROW_HEIGHT + DROPDOWN_PADDING * 2.0 + search_header_h + footer_h;
            let (popup_rect, chosen_placement) = place_bdd_rect(popup_h);
            let search_box_rect = search_open.then(|| {
                Rect::new(
                    popup_rect.origin.x + DROPDOWN_PADDING,
                    popup_rect.origin.y + DROPDOWN_PADDING,
                    row_w,
                    BREADCRUMB_DROPDOWN_SEARCH_HEIGHT,
                )
            });
            let empty_rect = Rect::new(
                popup_rect.origin.x + DROPDOWN_PADDING,
                popup_rect.origin.y + DROPDOWN_PADDING + search_header_h,
                row_w,
                DROPDOWN_ROW_HEIGHT - 2.0,
            );
            return Some(BreadcrumbDropdownLayout {
                anchor,
                popup_rect,
                chosen_placement,
                scroll_offset: 0,
                visible_items: Vec::new(),
                empty_rect: Some(empty_rect),
                search_box_rect,
                footer_rect: make_footer_rect(popup_rect),
            });
        }

        let natural_h = total as f32 * DROPDOWN_ROW_HEIGHT
            + DROPDOWN_PADDING * 2.0
            + search_header_h
            + footer_h;
        let (popup_rect, chosen_placement) = place_bdd_rect(natural_h);
        let search_box_rect = search_open.then(|| {
            Rect::new(
                popup_rect.origin.x + DROPDOWN_PADDING,
                popup_rect.origin.y + DROPDOWN_PADDING,
                row_w,
                BREADCRUMB_DROPDOWN_SEARCH_HEIGHT,
            )
        });
        let avail_list_h =
            (popup_rect.height() - DROPDOWN_PADDING * 2.0 - search_header_h - footer_h)
                .max(DROPDOWN_ROW_HEIGHT);
        let visible_count =
            ((avail_list_h / DROPDOWN_ROW_HEIGHT).floor().max(1.0) as usize).min(total);
        let max_scroll = total.saturating_sub(visible_count);
        let clamped_scroll = scroll_offset.min(max_scroll);
        let list_top_y = popup_rect.origin.y + DROPDOWN_PADDING + search_header_h;
        let mut visible_items = Vec::with_capacity(visible_count);
        for row_idx in 0..visible_count {
            let pos = clamped_scroll + row_idx;
            let orig_idx = filtered_indices.map_or(pos, |indices| indices[pos]);
            visible_items.push((
                orig_idx,
                Rect::new(
                    popup_rect.origin.x + DROPDOWN_PADDING,
                    list_top_y + row_idx as f32 * DROPDOWN_ROW_HEIGHT,
                    row_w,
                    DROPDOWN_ROW_HEIGHT - 2.0,
                ),
            ));
        }
        Some(BreadcrumbDropdownLayout {
            anchor,
            popup_rect,
            chosen_placement,
            scroll_offset: clamped_scroll,
            visible_items,
            empty_rect: None,
            search_box_rect,
            footer_rect: make_footer_rect(popup_rect),
        })
    }

    #[must_use]
    pub fn breadcrumb_dropdown_overlay_transition_snapshot(
        &self,
        root_node: u64,
        desc: &AddressBarDesc,
        state: &AddressBarState,
    ) -> Option<crate::layout_transition::OverlayLayoutTransitionSnapshot> {
        let bdd = self.compute_breadcrumb_dropdown_layout_for_state(desc, state)?;
        let segment_key = match bdd.anchor {
            BreadcrumbDropdownAnchor::Root => "root".to_owned(),
            BreadcrumbDropdownAnchor::Overflow => "overflow".to_owned(),
            BreadcrumbDropdownAnchor::Segment(idx) => desc.segments.get(idx).map_or_else(
                || format!("seg:{idx}"),
                |seg| {
                    let norm = crate::layout_transition::normalize_path_for_layout_key(&seg.path);
                    if norm.is_empty() {
                        format!("seg:{idx}:{}", seg.label)
                    } else {
                        format!("seg:{idx}:{norm}")
                    }
                },
            ),
        };
        let dataset_epoch =
            crate::layout_transition::stable_layout_item_key("address_bar_bdd_epoch", &segment_key);
        let search_header_h = if bdd.search_box_rect.is_some() {
            BREADCRUMB_DROPDOWN_SEARCH_HEIGHT + BREADCRUMB_DROPDOWN_SEARCH_GAP
        } else {
            0.0
        };
        let footer_h = if bdd.footer_rect.is_some() {
            compute_input_dropdown_footer_height(desc.breadcrumb_dropdown_footer.as_ref())
        } else {
            0.0
        };
        let list_viewport = Rect::new(
            bdd.popup_rect.origin.x + DROPDOWN_PADDING,
            bdd.popup_rect.origin.y + DROPDOWN_PADDING + search_header_h,
            (bdd.popup_rect.width() - DROPDOWN_PADDING * 2.0).max(0.0),
            (bdd.popup_rect.height() - DROPDOWN_PADDING * 2.0 - search_header_h - footer_h)
                .max(0.0),
        );
        let scroll_y = bdd.scroll_offset as f32 * DROPDOWN_ROW_HEIGHT;
        let scroll_offset = Vec2::new(0.0, scroll_y);
        let mut counts: rustc_hash::FxHashMap<String, usize> = rustc_hash::FxHashMap::default();
        let mut items = Vec::with_capacity(bdd.visible_items.len());
        for &(item_idx, row_r) in &bdd.visible_items {
            let Some(item) = desc.breadcrumb_dropdown_items.get(item_idx) else {
                continue;
            };
            let norm_path = crate::layout_transition::normalize_path_for_layout_key(&item.path);
            let raw_id = if norm_path.is_empty() {
                item.label.clone()
            } else {
                norm_path
            };
            let seen = counts.entry(raw_id.clone()).or_insert(0);
            let ordinal = *seen;
            *seen += 1;
            let disambiguated = if ordinal == 0 {
                raw_id
            } else {
                format!("{raw_id}#{ordinal}")
            };
            let key = crate::layout_transition::stable_layout_item_key_pair(
                "address_bar_bdd",
                &segment_key,
                &disambiguated,
            );
            let local_rect = crate::layout_transition::to_container_local_rect(
                row_r,
                list_viewport.origin,
                scroll_offset,
            );
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, true));
        }
        Some(crate::input_dropdown::build_overlay_dropdown_snapshot(
            address_bar_breadcrumb_dropdown_overlay_key(root_node),
            list_viewport,
            scroll_y,
            dataset_epoch,
            false,
            items,
        ))
    }

    #[must_use]
    pub fn dropdown_overlay_transition_snapshot(
        &self,
        root_node: u64,
        desc: &AddressBarDesc,
        state: &AddressBarState,
    ) -> Option<crate::layout_transition::OverlayLayoutTransitionSnapshot> {
        let dd = self.compute_dropdown_layout(desc, state.editing, state.dropdown_open)?;
        let (mode, raw_items) = desc.active_dropdown_items(state.editing)?;
        let structured = desc.active_dropdown_structured_items(mode);
        let (namespace, dataset_epoch) = match mode {
            AddressBarDropdownMode::History => ("address_bar_history", 1u64),
            AddressBarDropdownMode::Completion => ("address_bar_completion", 2u64),
        };
        let footer_h = compute_input_dropdown_footer_height(desc.dropdown_footer.as_ref());
        let list_viewport = Rect::new(
            dd.popup_rect.origin.x + DROPDOWN_PADDING,
            dd.popup_rect.origin.y + DROPDOWN_PADDING,
            (dd.popup_rect.width() - DROPDOWN_PADDING * 2.0).max(0.0),
            (dd.popup_rect.height() - DROPDOWN_PADDING * 2.0 - footer_h).max(0.0),
        );
        let mut counts: rustc_hash::FxHashMap<String, usize> = rustc_hash::FxHashMap::default();
        let mut items = Vec::with_capacity(dd.item_rects.len());
        for (idx, &row_r) in dd.item_rects.iter().enumerate() {
            let candidate = structured
                .and_then(|list| list.get(idx))
                .map(|it| {
                    if it.path.is_empty() {
                        it.label.as_str()
                    } else {
                        it.path.as_str()
                    }
                })
                .or_else(|| raw_items.get(idx).map(String::as_str));
            let Some(raw) = candidate else {
                continue;
            };
            let norm = crate::layout_transition::normalize_path_for_layout_key(raw);
            let base_id = if norm.is_empty() {
                raw.to_owned()
            } else {
                norm
            };
            let seen = counts.entry(base_id.clone()).or_insert(0);
            let ordinal = *seen;
            *seen += 1;
            let disambiguated = if ordinal == 0 {
                base_id
            } else {
                format!("{base_id}#{ordinal}")
            };
            let key = crate::layout_transition::stable_layout_item_key(namespace, &disambiguated);
            let local_rect = crate::layout_transition::to_container_local_rect(
                row_r,
                list_viewport.origin,
                Vec2::ZERO,
            );
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, true));
        }
        Some(crate::input_dropdown::build_overlay_dropdown_snapshot(
            address_bar_dropdown_overlay_key(root_node),
            list_viewport,
            0.0,
            dataset_epoch,
            false,
            items,
        ))
    }

    #[must_use]
    pub fn search_text_rect(&self, show_clear: bool) -> Option<Rect> {
        let sr = self.search_rect?;
        if self.search_collapsed {
            return None;
        }
        let icon_on_right = self
            .search_icon_rect
            .is_some_and(|ir| ir.center().x >= sr.center().x);
        let (left_x, right_x) = if icon_on_right {
            let left = sr.origin.x + 10.0;
            let right = if show_clear {
                self.search_clear_rect
                    .map_or(sr.max().x - 8.0, |cr| cr.origin.x - 4.0)
            } else {
                self.search_icon_rect
                    .map_or(sr.max().x - 8.0, |ir| ir.origin.x - 6.0)
            };
            (left, right)
        } else {
            let left = self
                .search_icon_rect
                .map_or(sr.origin.x + 8.0, |ir| ir.max().x + 6.0);
            let right = if show_clear {
                self.search_clear_rect
                    .map_or(sr.max().x - 6.0, |cr| cr.origin.x - 6.0)
            } else {
                sr.max().x - 6.0
            };
            (left, right)
        };
        let width = (right_x - left_x).max(0.0);
        Some(Rect::new(left_x, sr.origin.y, width, sr.size.y.max(0.0)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddressBarDesc {
    pub rect: Rect,
    pub full_path: String,
    pub segments: Vec<PathSegment>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub can_go_up: bool,
    pub show_nav_buttons: bool,
    pub show_refresh: bool,
    pub show_search: bool,
    pub search_placeholder: String,
    pub chrome_style: AddressBarChromeStyle,
    pub search_icon_placement: SearchIconPlacement,
    pub history_paths: Vec<String>,
    pub history_items: Vec<BreadcrumbDropdownItem>,
    pub completion_suggestions: Vec<String>,
    pub completion_items: Vec<BreadcrumbDropdownItem>,
    pub completion_hint: Option<String>,
    pub breadcrumb_dropdown_items: Vec<BreadcrumbDropdownItem>,
    pub breadcrumb_dropdown_empty_label: String,
    pub search_config: SearchConfig,
    pub record_history: bool,
    pub path_source: SearchSource,
    pub z: u16,
    pub viewport: Option<Rect>,
    pub dropdown_footer: Option<InputDropdownFooter>,
    pub breadcrumb_dropdown_footer: Option<InputDropdownFooter>,
    pub surface_override: Option<SurfaceOverride>,
}

impl AddressBarDesc {
    #[must_use]
    pub fn new(rect: Rect, segments: Vec<String>) -> Self {
        let mut path_segments = Vec::with_capacity(segments.len());
        let mut acc = String::new();
        for (idx, label) in segments.into_iter().enumerate() {
            if idx > 0 {
                acc.push('/');
            }
            acc.push_str(&label);
            let mut seg = PathSegment::new(label, acc.clone());
            if idx == 0 {
                seg.icon = Some(FluentIcon::Folder);
            }
            path_segments.push(seg);
        }
        let full_path = if acc.is_empty() { "/".to_owned() } else { acc };
        let can_go_up = path_segments.len() > 1;
        Self {
            rect,
            full_path,
            segments: path_segments,
            can_go_back: true,
            can_go_forward: false,
            can_go_up,
            show_nav_buttons: true,
            show_refresh: true,
            show_search: false,
            search_placeholder: String::new(),
            chrome_style: AddressBarChromeStyle::BorderlessPill,
            search_icon_placement: SearchIconPlacement::Right,
            history_paths: Vec::new(),
            history_items: Vec::new(),
            completion_suggestions: Vec::new(),
            completion_items: Vec::new(),
            completion_hint: None,
            breadcrumb_dropdown_items: Vec::new(),
            breadcrumb_dropdown_empty_label: "No subfolders".to_owned(),
            search_config: SearchConfig::new(),
            record_history: true,
            path_source: SearchSource::Local,
            z: DEFAULT_ADDRESS_BAR_Z,
            viewport: None,
            dropdown_footer: None,
            breadcrumb_dropdown_footer: None,
            surface_override: None,
        }
    }

    #[must_use]
    pub fn with_path_segments(
        rect: Rect,
        full_path: impl Into<String>,
        segments: Vec<PathSegment>,
    ) -> Self {
        let can_go_up = segments.len() > 1;
        Self {
            rect,
            full_path: full_path.into(),
            segments,
            can_go_back: false,
            can_go_forward: false,
            can_go_up,
            show_nav_buttons: true,
            show_refresh: true,
            show_search: false,
            search_placeholder: String::new(),
            chrome_style: AddressBarChromeStyle::BorderlessPill,
            search_icon_placement: SearchIconPlacement::Right,
            history_paths: Vec::new(),
            history_items: Vec::new(),
            completion_suggestions: Vec::new(),
            completion_items: Vec::new(),
            completion_hint: None,
            breadcrumb_dropdown_items: Vec::new(),
            breadcrumb_dropdown_empty_label: "No subfolders".to_owned(),
            search_config: SearchConfig::new(),
            record_history: true,
            path_source: SearchSource::Local,
            z: DEFAULT_ADDRESS_BAR_Z,
            viewport: None,
            dropdown_footer: None,
            breadcrumb_dropdown_footer: None,
            surface_override: None,
        }
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn with_nav_state(
        mut self,
        can_go_back: bool,
        can_go_forward: bool,
        can_go_up: bool,
    ) -> Self {
        self.can_go_back = can_go_back;
        self.can_go_forward = can_go_forward;
        self.can_go_up = can_go_up;
        self
    }

    #[must_use]
    pub fn with_nav_buttons(mut self, show: bool) -> Self {
        self.show_nav_buttons = show;
        self
    }

    #[must_use]
    pub fn with_refresh(mut self, show: bool) -> Self {
        self.show_refresh = show;
        self
    }

    #[must_use]
    pub fn with_search(mut self, placeholder: impl Into<String>) -> Self {
        self.show_search = true;
        self.search_placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub fn without_search(mut self) -> Self {
        self.show_search = false;
        self
    }

    #[must_use]
    pub fn with_chrome_style(mut self, style: AddressBarChromeStyle) -> Self {
        self.chrome_style = style;
        self
    }

    #[must_use]
    pub fn with_dropdown_footer(mut self, footer: InputDropdownFooter) -> Self {
        self.dropdown_footer = Some(footer);
        self
    }

    #[must_use]
    pub fn with_breadcrumb_dropdown_footer(mut self, footer: InputDropdownFooter) -> Self {
        self.breadcrumb_dropdown_footer = Some(footer);
        self
    }

    #[must_use]
    pub fn effective_breadcrumb_dropdown_empty_label(&self, filtering: bool) -> &str {
        if filtering && !self.breadcrumb_dropdown_items.is_empty() {
            BREADCRUMB_DROPDOWN_NO_MATCH_LABEL
        } else {
            &self.breadcrumb_dropdown_empty_label
        }
    }

    #[must_use]
    pub fn with_search_icon_placement(mut self, placement: SearchIconPlacement) -> Self {
        self.search_icon_placement = placement;
        self
    }

    #[must_use]
    pub fn with_history_paths(mut self, history_paths: Vec<String>) -> Self {
        self.history_paths = history_paths;
        self.history_items.clear();
        self
    }

    #[must_use]
    pub fn with_history_items(mut self, items: Vec<BreadcrumbDropdownItem>) -> Self {
        self.history_paths = items.iter().map(|item| item.path.clone()).collect();
        self.history_items = items;
        self
    }

    #[must_use]
    pub fn with_completion_suggestions(mut self, suggestions: Vec<String>) -> Self {
        self.completion_suggestions = suggestions;
        self.completion_items.clear();
        self
    }

    #[must_use]
    pub fn with_completion_items(mut self, items: Vec<BreadcrumbDropdownItem>) -> Self {
        self.completion_suggestions = items.iter().map(|item| item.path.clone()).collect();
        self.completion_items = items;
        self
    }

    #[must_use]
    pub fn active_dropdown_structured_items(
        &self,
        mode: AddressBarDropdownMode,
    ) -> Option<&[BreadcrumbDropdownItem]> {
        match mode {
            AddressBarDropdownMode::Completion if !self.completion_items.is_empty() => {
                Some(&self.completion_items)
            }
            AddressBarDropdownMode::History if !self.history_items.is_empty() => {
                Some(&self.history_items)
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn with_completion_hint(mut self, hint: impl Into<String>) -> Self {
        let hint = hint.into();
        self.completion_hint = (!hint.is_empty()).then_some(hint);
        self
    }

    #[must_use]
    pub fn with_breadcrumb_dropdown_items(mut self, items: Vec<BreadcrumbDropdownItem>) -> Self {
        self.breadcrumb_dropdown_items = items;
        self
    }

    #[must_use]
    pub fn with_breadcrumb_dropdown_empty_label(mut self, label: impl Into<String>) -> Self {
        self.breadcrumb_dropdown_empty_label = label.into();
        self
    }

    #[must_use]
    pub fn active_dropdown_items(
        &self,
        editing: bool,
    ) -> Option<(AddressBarDropdownMode, &[String])> {
        if editing && !self.completion_suggestions.is_empty() {
            Some((
                AddressBarDropdownMode::Completion,
                &self.completion_suggestions,
            ))
        } else if !self.history_paths.is_empty() {
            Some((AddressBarDropdownMode::History, &self.history_paths))
        } else {
            None
        }
    }

    #[must_use]
    pub fn inline_completion_suffix<'a>(&'a self, current_text: &str) -> Option<&'a str> {
        if current_text.is_empty() {
            return None;
        }
        let candidate = self
            .completion_hint
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.completion_suggestions.first().map(String::as_str))?;
        if candidate.len() <= current_text.len() {
            return None;
        }
        unbound_text::strip_prefix_ignore_ascii_case(candidate, current_text)
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_search_config(mut self, config: SearchConfig) -> Self {
        self.search_config = config;
        self
    }

    #[must_use]
    pub const fn with_record_history(mut self, record: bool) -> Self {
        self.record_history = record;
        self
    }

    #[must_use]
    pub const fn with_path_source(mut self, source: SearchSource) -> Self {
        self.path_source = source;
        self
    }

    #[must_use]
    pub fn path_search_desc(&self, layout: &AddressBarLayout) -> SearchBoxDesc {
        let mut items: Vec<SearchItem> = self
            .completion_suggestions
            .iter()
            .map(|s| SearchItem::new(s.clone(), s.clone()))
            .collect();
        if items.is_empty() {
            if let Some(hint) = self.completion_hint.as_deref().filter(|s| !s.is_empty()) {
                items.push(SearchItem::new(hint, hint));
            }
        }
        SearchBoxDesc::new(layout.address_rect)
            .with_label("Address bar")
            .with_mode(SearchBoxMode::DropdownSuggest)
            .with_completion(CompletionMode::InlineGhost)
            .with_selection_mode(SearchSelectionMode::Single)
            .with_source(self.path_source)
            .with_search_config(self.search_config)
            .with_items(items)
            .with_record_history(self.record_history)
            .with_max_history_display(DROPDOWN_FALLBACK_HISTORY_ITEMS)
            .with_row_height(DROPDOWN_ROW_HEIGHT)
            .with_z(self.z)
    }

    #[must_use]
    pub fn inline_search_desc(&self, layout: &AddressBarLayout) -> Option<SearchBoxDesc> {
        let sr = layout.search_rect?;
        Some(
            SearchBoxDesc::new(sr)
                .with_label("Search")
                .with_placeholder(self.search_placeholder.clone())
                .with_mode(SearchBoxMode::InlineFilter)
                .with_completion(CompletionMode::None)
                .with_search_config(self.search_config)
                .with_collapse_below_width(None)
                .with_record_history(false)
                .with_z(self.z),
        )
    }

    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    #[must_use]
    pub fn root_icon(&self) -> WidgetIcon {
        match self.segments.first().map(PathSegment::effective_icon) {
            Some(WidgetIcon::None) | None => WidgetIcon::fluent(FluentIcon::Folder),
            Some(icon) => icon,
        }
    }

    #[must_use]
    pub fn full_path(&self) -> String {
        if !self.full_path.is_empty() {
            return self.full_path.clone();
        }
        if self.segments.is_empty() {
            "/".to_owned()
        } else {
            self.segments
                .iter()
                .map(|s| s.label.as_str())
                .collect::<Vec<_>>()
                .join("/")
        }
    }
}

#[must_use]
fn estimate_segment_label_width(label: &str) -> f32 {
    let text_w: f32 = label
        .chars()
        .map(|ch| {
            if !ch.is_ascii() {
                14.5
            } else if matches!(ch, 'W' | 'M' | 'm' | 'w' | '@' | '%') {
                11.5
            } else if ch.is_ascii_uppercase() {
                9.5
            } else if matches!(
                ch,
                'i' | 'l'
                    | 'I'
                    | '1'
                    | 't'
                    | 'f'
                    | 'r'
                    | 'j'
                    | '.'
                    | ','
                    | ':'
                    | ';'
                    | '\''
                    | '!'
                    | '|'
                    | ' '
            ) {
                5.0
            } else {
                7.8
            }
        })
        .sum();
    (text_w + 16.0).max(32.0)
}

#[must_use]
pub fn compute_layout(desc: &AddressBarDesc) -> AddressBarLayout {
    let r = desc.rect;
    let btn_w = NAV_BUTTON_WIDTH.min(r.size.x.max(16.0));
    let btn_h = NAV_BUTTON_HEIGHT.min(r.size.y.max(16.0));
    let btn_y = r.origin.y + (r.size.y - btn_h) * 0.5;
    let mut left_x = r.origin.x;

    let (back_rect, forward_rect, up_rect) = if desc.show_nav_buttons {
        let back = Rect::new(left_x, btn_y, btn_w, btn_h);
        left_x += btn_w + NAV_BUTTON_GAP;
        let forward = Rect::new(left_x, btn_y, btn_w, btn_h);
        left_x += btn_w + NAV_BUTTON_GAP;
        let up = Rect::new(left_x, btn_y, btn_w, btn_h);
        left_x += btn_w + NAV_BUTTON_GAP;
        (Some(back), Some(forward), Some(up))
    } else {
        (None, None, None)
    };

    let refresh_rect = if desc.show_refresh {
        let refresh = Rect::new(left_x, btn_y, btn_w, btn_h);
        left_x += btn_w + NAV_BUTTON_GAP;
        Some(refresh)
    } else {
        None
    };

    if desc.show_nav_buttons || desc.show_refresh {
        left_x += NAV_TO_ADDRESS_GAP - NAV_BUTTON_GAP;
    }

    let (search_rect, search_collapsed, search_icon_rect, search_clear_rect, right_limit) = if desc
        .show_search
    {
        let collapsed = r.size.x < SEARCH_COLLAPSE_THRESHOLD;
        let sw = if collapsed {
            r.size.y.clamp(28.0, ADDRESS_BAR_HEIGHT)
        } else {
            (r.size.x * 0.26).clamp(240.0, 300.0)
        };
        let sx = (r.max().x - sw).max(left_x);
        let sr = Rect::new(sx, r.origin.y, (r.max().x - sx).max(0.0), r.size.y);
        let (icon_r, clear_r) = if collapsed {
            let icon_s = 24.0f32.min(sr.size.y).min(sr.size.x);
            let icon_y = sr.origin.y + (sr.size.y - icon_s) * 0.5;
            let ir = Rect::new(
                sr.origin.x + (sr.size.x - icon_s) * 0.5,
                icon_y,
                icon_s,
                icon_s,
            );
            (ir, None)
        } else {
            let icon_s = 16.0f32.min(sr.size.y).min(sr.size.x);
            let icon_y = sr.origin.y + (sr.size.y - icon_s) * 0.5;
            let clear_s = 22.0f32.min(sr.size.y).min(sr.size.x);
            let clear_y = sr.origin.y + (sr.size.y - clear_s) * 0.5;
            match desc.search_icon_placement {
                SearchIconPlacement::Right => {
                    let icon_x = (sr.max().x - icon_s - 8.0).max(sr.origin.x);
                    let ir = Rect::new(icon_x, icon_y, icon_s, icon_s);
                    let clear_x = (ir.origin.x - clear_s - 2.0).max(sr.origin.x + 4.0);
                    (ir, Some(Rect::new(clear_x, clear_y, clear_s, clear_s)))
                }
                SearchIconPlacement::Left => {
                    let icon_x = (sr.origin.x + 8.0).min((sr.max().x - icon_s).max(sr.origin.x));
                    let ir = Rect::new(icon_x, icon_y, icon_s, icon_s);
                    let clear_x = (sr.max().x - clear_s - 4.0)
                        .max(ir.max().x + 4.0)
                        .min((sr.max().x - clear_s).max(sr.origin.x));
                    (ir, Some(Rect::new(clear_x, clear_y, clear_s, clear_s)))
                }
            }
        };
        (
            Some(sr),
            collapsed,
            Some(icon_r),
            clear_r,
            (sx - SECTION_GAP).max(left_x),
        )
    } else {
        (None, false, None, None, r.max().x)
    };

    let address_rect = Rect::new(
        left_x,
        r.origin.y,
        (right_limit - left_x).max(0.0),
        r.size.y,
    );
    let root_icon_rect = if address_rect.width() < 24.0 {
        Rect::new(
            address_rect.origin.x,
            address_rect.origin.y + (address_rect.size.y - ROOT_ICON_SIZE) * 0.5,
            0.0,
            0.0,
        )
    } else {
        let icon_w = ROOT_ICON_SIZE.min((address_rect.width() - 8.0).max(0.0));
        Rect::new(
            address_rect.origin.x + 8.0,
            address_rect.origin.y + (address_rect.size.y - ROOT_ICON_SIZE) * 0.5,
            icon_w,
            ROOT_ICON_SIZE,
        )
    };

    let inner_y = address_rect.origin.y + 3.0;
    let inner_h = (address_rect.size.y - 6.0).max(16.0);
    let history_dropdown_rect: Option<Rect> = None;
    let clear_s = EDIT_CLEAR_SIZE
        .min(address_rect.size.y)
        .min(address_rect.size.x);
    let clear_y = address_rect.origin.y + (address_rect.size.y - clear_s) * 0.5;
    let clear_right =
        history_dropdown_rect.map_or(address_rect.max().x - 4.0, |hr| hr.origin.x - 2.0);
    let clear_x = (clear_right - clear_s).max(root_icon_rect.max().x + 4.0);
    let edit_clear_rect = (clear_s > 0.0 && clear_x + clear_s <= address_rect.max().x)
        .then_some(Rect::new(clear_x, clear_y, clear_s, clear_s));
    let right_content_edge =
        history_dropdown_rect.map_or(address_rect.max().x, |hr| hr.origin.x - 2.0);

    let root_chevron_rect = if !desc.segments.is_empty()
        && root_icon_rect.max().x + 2.0 + ROOT_CHEVRON_WIDTH <= right_content_edge
    {
        Some(Rect::new(
            root_icon_rect.max().x + 2.0,
            inner_y,
            ROOT_CHEVRON_WIDTH,
            inner_h,
        ))
    } else {
        None
    };
    let content_start_x =
        root_chevron_rect.map_or(root_icon_rect.max().x + 4.0, |rc| rc.max().x + 2.0);
    let available_total = (right_content_edge - content_start_x - MIN_EDIT_TRIGGER_WIDTH).max(0.0);

    let seg_widths: Vec<(f32, f32)> = desc
        .segments
        .iter()
        .map(|seg| {
            let mut label_w = estimate_segment_label_width(&seg.label);
            if seg.trailing_icon.is_some() {
                label_w += SEGMENT_TRAILING_ICON_SIZE + SEGMENT_TRAILING_ICON_GAP + 4.0;
            }
            let chev_w = if seg.has_subfolders {
                CHEVRON_WIDTH
            } else {
                0.0
            };
            (label_w, chev_w)
        })
        .collect();

    let total_segs_w: f32 = seg_widths.iter().map(|(lw, cw)| lw + cw + 2.0).sum();

    let mut overflow_count = 0usize;
    if total_segs_w > available_total && desc.segments.len() > 1 {
        let budget_with_overflow = (available_total - OVERFLOW_BUTTON_WIDTH - 2.0).max(0.0);
        let mut remaining_w = total_segs_w;
        while overflow_count + 1 < desc.segments.len() && remaining_w > budget_with_overflow {
            let (lw, cw) = seg_widths[overflow_count];
            remaining_w -= lw + cw + 2.0;
            overflow_count += 1;
        }
    }

    let mut cursor_x = content_start_x;
    let overflow_rect = if overflow_count > 0 {
        let ov = Rect::new(cursor_x, inner_y, OVERFLOW_BUTTON_WIDTH, inner_h);
        cursor_x = ov.max().x + 2.0;
        Some(ov)
    } else {
        None
    };

    let mut segments = Vec::with_capacity(desc.segments.len().saturating_sub(overflow_count));
    let seg_right_limit = (right_content_edge - MIN_EDIT_TRIGGER_WIDTH).max(cursor_x);
    for (idx, &(label_w, chev_w)) in seg_widths.iter().enumerate().skip(overflow_count) {
        let max_w = (seg_right_limit - cursor_x).max(0.0);
        if max_w < 16.0 && !segments.is_empty() {
            break;
        }
        let actual_label_w = label_w.min((max_w - chev_w).max(16.0));
        let label_rect = Rect::new(cursor_x, inner_y, actual_label_w, inner_h);
        let trailing_icon_rect = if desc
            .segments
            .get(idx)
            .is_some_and(|seg| seg.trailing_icon.is_some())
            && actual_label_w >= SEGMENT_TRAILING_ICON_SIZE + 8.0
        {
            Some(Rect::new(
                label_rect.max().x - SEGMENT_TRAILING_ICON_SIZE - 4.0,
                label_rect.origin.y + (label_rect.height() - SEGMENT_TRAILING_ICON_SIZE) * 0.5,
                SEGMENT_TRAILING_ICON_SIZE,
                SEGMENT_TRAILING_ICON_SIZE,
            ))
        } else {
            None
        };
        cursor_x = label_rect.max().x;
        let chevron_rect = if chev_w > 0.0 && cursor_x + chev_w <= right_content_edge {
            let cr = Rect::new(cursor_x, inner_y, chev_w, inner_h);
            cursor_x = cr.max().x;
            Some(cr)
        } else {
            None
        };
        cursor_x += 2.0;
        segments.push(SegmentLayout {
            index: idx,
            label_rect,
            trailing_icon_rect,
            chevron_rect,
        });
    }

    let edit_trigger_rect = Rect::new(
        cursor_x.min(right_content_edge),
        address_rect.origin.y,
        (right_content_edge - cursor_x).max(0.0),
        address_rect.size.y,
    );

    AddressBarLayout {
        back_rect,
        forward_rect,
        up_rect,
        refresh_rect,
        address_rect,
        root_icon_rect,
        root_chevron_rect,
        overflow_count,
        overflow_rect,
        segments,
        edit_trigger_rect,
        edit_clear_rect,
        history_dropdown_rect,
        search_rect,
        search_collapsed,
        search_icon_rect,
        search_clear_rect,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddressBarKeyOutcome {
    pub handled: bool,
    pub copied: Option<String>,
    pub cut: Option<String>,
    pub paste_requested: bool,
}

impl AddressBarKeyOutcome {
    const fn from_handled(handled: bool) -> Self {
        Self {
            handled,
            copied: None,
            cut: None,
            paste_requested: false,
        }
    }

    fn from_text_outcome(outcome: TextInputOutcome) -> Self {
        let handled = outcome.changed
            || outcome.copied.is_some()
            || outcome.cut.is_some()
            || outcome.paste_requested;
        Self {
            handled,
            copied: outcome.copied,
            cut: outcome.cut,
            paste_requested: outcome.paste_requested,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AddressBarPointerDragTarget {
    EditPath,
    InlineSearch,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AddressBarState {
    pub editing: bool,
    pub edit_buffer: String,
    pub back_stack: Vec<Vec<String>>,
    pub forward_stack: Vec<Vec<String>>,
    pub edit_core: TextEditState,
    pub search_core: TextEditState,
    pub search_focused: bool,
    pub pending_events: Vec<AddressBarEvent>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub can_go_up: bool,
    pub dropdown_open: bool,
    pub dropdown_highlighted: Option<usize>,
    pub breadcrumb_dropdown_anchor: Option<BreadcrumbDropdownAnchor>,
    pub breadcrumb_dropdown_highlighted: Option<usize>,
    pub breadcrumb_dropdown_scroll: usize,
    pub breadcrumb_dropdown_search_open: bool,
    pub breadcrumb_dropdown_search_core: TextEditState,
    pub breadcrumb_dropdown_shortcut_popover: NestedHoverPopoverState,
    pub breadcrumb_dropdown_footer_keyboard_rect: Rect,
    pub hovered_hit: Option<AddressBarHitKind>,
    pub pressed_hit: Option<AddressBarHitKind>,
    pub path_search: SearchBoxState,
    pub inline_search: SearchBoxState,
    pub user_selected_suggestion: bool,
    pub dropdown_shortcut_popover: NestedHoverPopoverState,
    pub dropdown_footer_keyboard_rect: Rect,
    last_desc_history: Vec<String>,
    active_pointer_drag: Option<AddressBarPointerDragTarget>,
    edit_origin_path: Option<String>,
}

impl AddressBarState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn drain_events(&mut self) -> Vec<AddressBarEvent> {
        std::mem::take(&mut self.pending_events)
    }

    #[must_use]
    pub const fn query_seq(&self) -> u64 {
        self.path_search.query_seq
    }

    pub fn apply_async_completions(&mut self, seq: u64, suggestions: Vec<String>) -> bool {
        let items: Vec<SearchItem> = suggestions
            .into_iter()
            .map(|s| SearchItem::new(s.clone(), s))
            .collect();
        self.apply_async_search_items(seq, items)
    }

    pub fn apply_async_search_items(&mut self, seq: u64, items: Vec<SearchItem>) -> bool {
        if !self.path_search.apply_external_results(seq, items) {
            return false;
        }
        self.path_search.highlighted_index = None;
        self.dropdown_highlighted = None;
        self.user_selected_suggestion = false;
        true
    }

    pub fn push_history(&mut self, path: impl Into<String>) {
        let path = path.into();
        let trimmed = path.trim().to_owned();
        if !trimmed.is_empty() {
            self.path_search.push_history(trimmed.clone(), trimmed);
        }
    }

    #[must_use]
    pub fn history_entries(&self) -> &[SearchHistoryEntry] {
        &self.path_search.history
    }

    pub fn delete_history_at(&mut self, desc: &AddressBarDesc, index: usize) -> bool {
        self.sync_history_from_desc(desc);
        let Some(entry) = self.path_search.history.get(index).cloned() else {
            return false;
        };
        if !self.path_search.delete_history_item(&entry.id) {
            return false;
        }
        let remaining = self.path_search.history.len();
        if remaining == 0 {
            self.dropdown_highlighted = None;
            self.path_search.highlighted_index = None;
            self.user_selected_suggestion = false;
            if !self.editing {
                self.dropdown_open = false;
                self.path_search.open = false;
            }
        } else if let Some(curr) = self.dropdown_highlighted {
            let next = curr.min(remaining - 1);
            self.dropdown_highlighted = Some(next);
            self.path_search.highlighted_index = Some(next);
        }
        self.pending_events.push(AddressBarEvent::HistoryDeleted {
            index,
            path: entry.query,
        });
        true
    }

    pub fn clear_history(&mut self) {
        self.path_search.clear_history();
        self.dropdown_highlighted = None;
        self.path_search.highlighted_index = None;
        self.user_selected_suggestion = false;
    }

    fn sync_history_from_desc(&mut self, desc: &AddressBarDesc) {
        if self.last_desc_history != desc.history_paths {
            self.last_desc_history = desc.history_paths.clone();
            self.path_search.history.clear();
            for path in desc.history_paths.iter().take(self.path_search.history_cap) {
                let trimmed = path.trim();
                if !trimmed.is_empty() {
                    self.path_search.history.push(SearchHistoryEntry::new(
                        format!("history:{trimmed}"),
                        trimmed.to_owned(),
                        trimmed.to_owned(),
                    ));
                }
            }
        }
    }

    fn sync_path_to_legacy(&mut self) {
        self.edit_core = self.path_search.edit.clone();
        self.edit_buffer = self.path_search.edit.text().to_owned();
        self.dropdown_open = self.path_search.open;
        self.dropdown_highlighted = self.path_search.highlighted_index;
    }

    fn sync_legacy_to_path(&mut self) {
        if self.edit_core.text() != self.path_search.edit.text() {
            self.path_search.edit = self.edit_core.clone();
        }
        self.path_search.open = self.dropdown_open;
        self.path_search.highlighted_index = self.dropdown_highlighted;
    }

    fn sync_inline_to_legacy(&mut self) {
        self.search_core = self.inline_search.edit.clone();
        self.search_focused = self.inline_search.focused;
    }

    fn sync_legacy_to_inline(&mut self) {
        if self.search_core.text() != self.inline_search.edit.text() {
            self.inline_search.edit = self.search_core.clone();
        }
        self.inline_search.focused = self.search_focused;
    }

    fn active_dropdown_info(
        &self,
        desc: &AddressBarDesc,
    ) -> Option<(AddressBarDropdownMode, usize)> {
        if self.editing
            && (!desc.completion_suggestions.is_empty()
                || (matches!(desc.path_source, SearchSource::External { .. })
                    && !self.path_search.external_items.is_empty()))
        {
            let count = if matches!(desc.path_source, SearchSource::External { .. })
                && !self.path_search.external_items.is_empty()
            {
                self.path_search.external_items.len()
            } else {
                desc.completion_suggestions.len()
            };
            return Some((AddressBarDropdownMode::Completion, count));
        }
        let hist_count = if self.last_desc_history == desc.history_paths
            || (desc.history_paths.is_empty() && !self.path_search.history.is_empty())
        {
            self.path_search.history.len()
        } else {
            desc.history_paths.len()
        };
        if hist_count > 0 {
            Some((AddressBarDropdownMode::History, hist_count))
        } else {
            None
        }
    }

    pub fn resolve_dropdown_items(
        &mut self,
        desc: &AddressBarDesc,
    ) -> (Option<AddressBarDropdownMode>, Vec<ResolvedSearchItem>) {
        self.sync_history_from_desc(desc);
        self.sync_legacy_to_path();
        let layout = compute_layout(desc);
        let sb_desc = desc.path_search_desc(&layout);
        if self.editing
            && (!desc.completion_suggestions.is_empty()
                || (matches!(desc.path_source, SearchSource::External { .. })
                    && !self.path_search.external_items.is_empty()))
        {
            if matches!(desc.path_source, SearchSource::External { .. })
                && !self.path_search.external_items.is_empty()
            {
                let mut items = self.path_search.resolve_items(&sb_desc);
                items.retain(|r| !r.is_history);
                return (Some(AddressBarDropdownMode::Completion), items);
            }
            let trimmed = self.path_search.edit.text().trim();
            let matcher = SearchMatcher::with_config(desc.search_config);
            let items = desc
                .completion_suggestions
                .iter()
                .map(|suggestion| {
                    let (title_char_ranges, score) = if trimmed.is_empty() {
                        (Vec::new(), 0)
                    } else {
                        let fields = [SearchField::new(suggestion, 100)];
                        if let Some(outcome) = matcher.match_fields(&fields, trimmed) {
                            let ranges = outcome
                                .field_matches
                                .iter()
                                .find(|fm| fm.field_index == 0)
                                .map(|fm| fm.char_ranges.clone())
                                .unwrap_or_default();
                            (ranges, outcome.score)
                        } else {
                            (Vec::new(), 0)
                        }
                    };
                    ResolvedSearchItem {
                        item: SearchItem::new(suggestion.clone(), suggestion.clone()),
                        title_char_ranges,
                        score,
                        is_history: false,
                    }
                })
                .collect();
            return (Some(AddressBarDropdownMode::Completion), items);
        }
        if self.path_search.history.is_empty() {
            return (None, Vec::new());
        }
        let items = self
            .path_search
            .history
            .iter()
            .map(|entry| ResolvedSearchItem {
                item: SearchItem::new(entry.id.clone(), entry.title.clone())
                    .with_leading_icon(FluentIcon::Refresh),
                title_char_ranges: Vec::new(),
                score: 0,
                is_history: true,
            })
            .collect();
        (Some(AddressBarDropdownMode::History), items)
    }

    #[must_use]
    pub fn inline_ghost_suffix(&mut self, desc: &AddressBarDesc) -> Option<String> {
        if !self.editing {
            return None;
        }
        self.sync_legacy_to_path();
        let layout = compute_layout(desc);
        let sb_desc = desc.path_search_desc(&layout);
        self.path_search.inline_ghost_suffix(&sb_desc).or_else(|| {
            desc.inline_completion_suffix(self.current_edit_text())
                .map(str::to_owned)
        })
    }

    #[must_use]
    pub fn current_edit_text(&self) -> &str {
        if self.edit_core.text().is_empty() && !self.edit_buffer.is_empty() {
            self.edit_buffer.as_str()
        } else {
            self.edit_core.text()
        }
    }

    pub fn begin_edit(&mut self, current_path: &str) {
        self.editing = true;
        self.edit_origin_path = Some(current_path.to_owned());
        self.user_selected_suggestion = false;
        self.search_focused = false;
        self.inline_search.focused = false;
        self.close_breadcrumb_dropdown();
        self.path_search.focused = true;
        self.path_search.open = true;
        self.path_search.highlighted_index = None;
        self.path_search.query_seq = self.path_search.query_seq.saturating_add(1);
        self.path_search.cache.invalidate();
        self.path_search.edit.set_text(current_path);
        self.path_search.edit.select_all();
        self.sync_path_to_legacy();
    }

    pub fn clear_edit(&mut self) -> bool {
        self.sync_legacy_to_path();
        if !self.editing || self.current_edit_text().is_empty() {
            return false;
        }
        self.path_search.edit.set_text("");
        self.path_search.query_seq = self.path_search.query_seq.saturating_add(1);
        self.path_search.cache.invalidate();
        self.path_search.highlighted_index = None;
        self.user_selected_suggestion = false;
        self.sync_path_to_legacy();
        self.pending_events.push(AddressBarEvent::EditCleared);
        true
    }

    pub fn open_history_dropdown(&mut self, desc: &AddressBarDesc) -> bool {
        self.sync_history_from_desc(desc);
        if self.path_search.history.is_empty() {
            return false;
        }
        self.close_breadcrumb_dropdown();
        self.path_search.open = true;
        self.path_search.highlighted_index = None;
        self.user_selected_suggestion = false;
        self.search_focused = false;
        self.inline_search.focused = false;
        self.sync_path_to_legacy();
        self.pending_events
            .push(AddressBarEvent::HistoryDropdownToggled(true));
        true
    }

    pub fn close_dropdown(&mut self) -> bool {
        if !self.dropdown_open && !self.path_search.open && !self.dropdown_shortcut_popover.open {
            return false;
        }
        self.dropdown_open = false;
        self.dropdown_highlighted = None;
        self.user_selected_suggestion = false;
        self.path_search.open = false;
        self.path_search.highlighted_index = None;
        self.dropdown_shortcut_popover.close();
        self.dropdown_footer_keyboard_rect = Rect::ZERO;
        true
    }

    pub fn update_breadcrumb_dropdown_hover(
        &mut self,
        desc: &AddressBarDesc,
        pos: Vec2,
        now_ms: u64,
    ) -> bool {
        let Some(footer) = desc.breadcrumb_dropdown_footer.as_ref().filter(|f| {
            self.is_breadcrumb_dropdown_open() && f.is_active() && !f.shortcuts.is_empty()
        }) else {
            return close_hover_popover_if_open(
                &mut self.breadcrumb_dropdown_shortcut_popover,
                &mut self.breadcrumb_dropdown_footer_keyboard_rect,
            );
        };
        let layout = compute_layout(desc);
        let Some(footer_rect) = layout
            .compute_breadcrumb_dropdown_layout_for_state(desc, self)
            .and_then(|bdd| bdd.footer_rect)
        else {
            return close_hover_popover_if_open(
                &mut self.breadcrumb_dropdown_shortcut_popover,
                &mut self.breadcrumb_dropdown_footer_keyboard_rect,
            );
        };
        let kb_rect = compute_footer_keyboard_rect(footer_rect);
        let viewport = desc
            .viewport
            .unwrap_or_else(|| Rect::new(0.0, 0.0, 1280.0, 720.0));
        let pop_rect = compute_shortcut_popover_rect(kb_rect, footer, viewport);
        self.breadcrumb_dropdown_footer_keyboard_rect = kb_rect;
        self.breadcrumb_dropdown_shortcut_popover
            .set_geometry(kb_rect, pop_rect);
        self.breadcrumb_dropdown_shortcut_popover
            .update_pointer(pos, now_ms)
    }

    pub fn update_dropdown_hover(&mut self, desc: &AddressBarDesc, pos: Vec2, now_ms: u64) -> bool {
        let bdd_changed = self.update_breadcrumb_dropdown_hover(desc, pos, now_ms);
        let Some(footer) = desc
            .dropdown_footer
            .as_ref()
            .filter(|f| self.dropdown_open && f.is_active() && !f.shortcuts.is_empty())
        else {
            return close_hover_popover_if_open(
                &mut self.dropdown_shortcut_popover,
                &mut self.dropdown_footer_keyboard_rect,
            ) || bdd_changed;
        };
        let layout = compute_layout(desc);
        let Some(dd) = self
            .active_dropdown_info(desc)
            .and_then(|(dd_mode, dd_count)| {
                layout.compute_dropdown_layout_for_count(
                    desc,
                    dd_mode,
                    dd_count,
                    self.dropdown_open,
                )
            })
        else {
            return close_hover_popover_if_open(
                &mut self.dropdown_shortcut_popover,
                &mut self.dropdown_footer_keyboard_rect,
            ) || bdd_changed;
        };
        let footer_h = INPUT_DROPDOWN_FOOTER_HEIGHT;
        let divider_y = (dd.popup_rect.max().y - footer_h - INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT)
            .max(dd.popup_rect.origin.y);
        let footer_rect = Rect::new(
            dd.popup_rect.origin.x,
            divider_y + INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
            dd.popup_rect.width(),
            footer_h,
        );
        let kb_rect = compute_footer_keyboard_rect(footer_rect);
        let viewport = desc
            .viewport
            .unwrap_or_else(|| Rect::new(0.0, 0.0, 1280.0, 720.0));
        let pop_rect = compute_shortcut_popover_rect(kb_rect, footer, viewport);
        self.dropdown_footer_keyboard_rect = kb_rect;
        self.dropdown_shortcut_popover
            .set_geometry(kb_rect, pop_rect);
        self.dropdown_shortcut_popover.update_pointer(pos, now_ms) || bdd_changed
    }

    pub fn tick_dropdown_hover(&mut self, now_ms: u64) -> bool {
        let edit_tick = self.dropdown_shortcut_popover.tick(now_ms);
        let bdd_tick = self.breadcrumb_dropdown_shortcut_popover.tick(now_ms);
        edit_tick || bdd_tick
    }

    #[must_use]
    pub fn owns_popup_point(&self, desc: &AddressBarDesc, pos: Vec2) -> bool {
        if self.dropdown_shortcut_popover.open && self.dropdown_shortcut_popover.contains_point(pos)
        {
            return true;
        }
        if self.breadcrumb_dropdown_shortcut_popover.open
            && self
                .breadcrumb_dropdown_shortcut_popover
                .contains_point(pos)
        {
            return true;
        }
        let layout = compute_layout(desc);
        if self.dropdown_open {
            if let Some((dd_mode, dd_count)) = self.active_dropdown_info(desc) {
                if let Some(dd) = layout.compute_dropdown_layout_for_count(
                    desc,
                    dd_mode,
                    dd_count,
                    self.dropdown_open,
                ) {
                    if dd.popup_rect.contains_point(pos) {
                        return true;
                    }
                }
            }
        }
        if self.is_breadcrumb_dropdown_open() {
            if let Some(bdd) = layout.compute_breadcrumb_dropdown_layout_for_state(desc, self) {
                if bdd.popup_rect.contains_point(pos) {
                    return true;
                }
            }
        }
        false
    }

    pub fn outside_dismiss(&mut self, now_ms: u64) -> bool {
        let was_active = self.editing
            || self.search_focused
            || self.dropdown_open
            || self.dropdown_shortcut_popover.open
            || self.breadcrumb_dropdown_anchor.is_some()
            || self.breadcrumb_dropdown_shortcut_popover.open;
        let path_active =
            self.editing || self.dropdown_open || self.path_search.focused || self.path_search.open;
        let inline_active =
            self.inline_search.focused || self.inline_search.open || self.search_focused;
        if path_active || inline_active {
            let dummy_rect = Rect::new(0.0, 0.0, 320.0, ADDRESS_BAR_HEIGHT);
            let dummy_sb = SearchBoxDesc::new(dummy_rect);
            if path_active {
                let _ = reduce_search_box(
                    &dummy_sb,
                    &mut self.path_search,
                    &SearchBoxEvent::OutsideDismiss { now_ms },
                );
            }
            if inline_active {
                let _ = reduce_search_box(
                    &dummy_sb,
                    &mut self.inline_search,
                    &SearchBoxEvent::OutsideDismiss { now_ms },
                );
            }
        }
        self.active_pointer_drag = None;
        self.handle_blur();
        was_active
    }

    #[must_use]
    pub fn is_breadcrumb_dropdown_open(&self) -> bool {
        self.breadcrumb_dropdown_anchor.is_some()
    }

    #[must_use]
    pub const fn is_breadcrumb_dropdown_search_open(&self) -> bool {
        self.breadcrumb_dropdown_search_open
    }

    #[must_use]
    pub fn is_breadcrumb_dropdown_filtering(&self) -> bool {
        self.breadcrumb_dropdown_search_open
            && !self
                .breadcrumb_dropdown_search_core
                .text()
                .trim()
                .is_empty()
    }

    #[must_use]
    pub fn breadcrumb_dropdown_search_query(&self) -> &str {
        self.breadcrumb_dropdown_search_core.text()
    }

    #[must_use]
    pub fn resolve_breadcrumb_dropdown_items(
        &self,
        desc: &AddressBarDesc,
    ) -> Vec<ResolvedBreadcrumbDropdownItem> {
        let trimmed = self.breadcrumb_dropdown_search_core.text().trim();
        if !self.breadcrumb_dropdown_search_open || trimmed.is_empty() {
            return desc
                .breadcrumb_dropdown_items
                .iter()
                .enumerate()
                .map(|(idx, item)| ResolvedBreadcrumbDropdownItem {
                    original_index: idx,
                    item: item.clone(),
                    label_char_ranges: Vec::new(),
                    score: 0,
                })
                .collect();
        }
        let matcher = SearchMatcher::with_config(desc.search_config);
        let mut hits: Vec<ResolvedBreadcrumbDropdownItem> = desc
            .breadcrumb_dropdown_items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                let outcome = matcher.match_text(&item.label, trimmed)?;
                let label_char_ranges = outcome
                    .field_matches
                    .iter()
                    .find(|fm| fm.field_index == 0)
                    .map(|fm| fm.char_ranges.clone())
                    .unwrap_or_default();
                Some(ResolvedBreadcrumbDropdownItem {
                    original_index: idx,
                    item: item.clone(),
                    label_char_ranges,
                    score: outcome.score,
                })
            })
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.original_index.cmp(&b.original_index))
        });
        hits
    }

    fn hide_breadcrumb_dropdown_search(&mut self) {
        self.breadcrumb_dropdown_search_open = false;
        self.breadcrumb_dropdown_search_core = TextEditState::new();
        self.breadcrumb_dropdown_highlighted = None;
        self.breadcrumb_dropdown_scroll = 0;
    }

    fn sync_breadcrumb_dropdown_after_query_change(&mut self, desc: &AddressBarDesc) {
        self.breadcrumb_dropdown_scroll = 0;
        if self.is_breadcrumb_dropdown_filtering() {
            let resolved = self.resolve_breadcrumb_dropdown_items(desc);
            self.breadcrumb_dropdown_highlighted = resolved.first().map(|r| r.original_index);
        } else {
            self.breadcrumb_dropdown_highlighted = None;
        }
    }

    pub fn open_breadcrumb_dropdown(&mut self, anchor: BreadcrumbDropdownAnchor) {
        self.close_dropdown();
        self.search_focused = false;
        self.inline_search.focused = false;
        self.breadcrumb_dropdown_anchor = Some(anchor);
        self.breadcrumb_dropdown_highlighted = None;
        self.breadcrumb_dropdown_scroll = 0;
        self.breadcrumb_dropdown_search_open = false;
        self.breadcrumb_dropdown_search_core = TextEditState::new();
        self.breadcrumb_dropdown_shortcut_popover.close();
        self.breadcrumb_dropdown_footer_keyboard_rect = Rect::ZERO;
    }

    pub fn close_breadcrumb_dropdown(&mut self) -> bool {
        if self.breadcrumb_dropdown_anchor.is_none()
            && !self.breadcrumb_dropdown_search_open
            && !self.breadcrumb_dropdown_shortcut_popover.open
        {
            return false;
        }
        self.breadcrumb_dropdown_anchor = None;
        self.breadcrumb_dropdown_highlighted = None;
        self.breadcrumb_dropdown_scroll = 0;
        self.breadcrumb_dropdown_search_open = false;
        self.breadcrumb_dropdown_search_core = TextEditState::new();
        self.breadcrumb_dropdown_shortcut_popover.close();
        self.breadcrumb_dropdown_footer_keyboard_rect = Rect::ZERO;
        true
    }

    pub fn handle_wheel(&mut self, desc: &AddressBarDesc, point: Vec2, delta_y: f32) -> bool {
        let layout = compute_layout(desc);
        let Some(dd) = layout.compute_breadcrumb_dropdown_layout_for_state(desc, self) else {
            return false;
        };
        if !dd.popup_rect.contains_point(point) {
            return false;
        }
        let total = self.resolve_breadcrumb_dropdown_items(desc).len();
        let visible_count = dd.visible_items.len().max(1);
        let max_scroll = total.saturating_sub(visible_count);
        if max_scroll == 0 || delta_y.abs() < f32::EPSILON {
            return true;
        }
        let step = if delta_y < 0.0 { 1isize } else { -1isize };
        let next = (self.breadcrumb_dropdown_scroll as isize + step).clamp(0, max_scroll as isize)
            as usize;
        self.breadcrumb_dropdown_scroll = next;
        true
    }

    fn move_breadcrumb_dropdown_highlight(&mut self, desc: &AddressBarDesc, delta: isize) -> bool {
        let resolved = self.resolve_breadcrumb_dropdown_items(desc);
        let total = resolved.len();
        if self.breadcrumb_dropdown_anchor.is_none() || total == 0 {
            return false;
        }
        let next_pos = match self
            .breadcrumb_dropdown_highlighted
            .and_then(|orig| resolved.iter().position(|r| r.original_index == orig))
        {
            None => {
                if delta >= 0 {
                    0
                } else {
                    total - 1
                }
            }
            Some(curr_pos) => (curr_pos as isize + delta).rem_euclid(total as isize) as usize,
        };
        self.breadcrumb_dropdown_highlighted = Some(resolved[next_pos].original_index);
        let visible_count = compute_layout(desc)
            .compute_breadcrumb_dropdown_layout_for_state(desc, self)
            .map_or(total.max(1), |dd| dd.visible_items.len().max(1));
        if next_pos < self.breadcrumb_dropdown_scroll {
            self.breadcrumb_dropdown_scroll = next_pos;
        } else if next_pos >= self.breadcrumb_dropdown_scroll + visible_count {
            self.breadcrumb_dropdown_scroll = next_pos + 1 - visible_count;
        }
        true
    }

    #[must_use]
    pub fn resolve_completion(&self, desc: &AddressBarDesc) -> Option<String> {
        if !self.editing {
            return None;
        }
        if let Some((AddressBarDropdownMode::Completion, items)) = desc.active_dropdown_items(true)
        {
            return self
                .dropdown_highlighted
                .and_then(|idx| items.get(idx))
                .or_else(|| items.first())
                .cloned();
        }
        if let Some(hint) = desc.completion_hint.as_deref().filter(|s| !s.is_empty()) {
            return Some(hint.to_owned());
        }
        if self.dropdown_open {
            if let Some(idx) = self.dropdown_highlighted {
                if let Some(entry) = self.path_search.history.get(idx) {
                    return Some(entry.title.clone());
                }
                if let Some(path) = desc.history_paths.get(idx) {
                    return Some(path.clone());
                }
            }
        }
        None
    }

    pub fn accept_completion(&mut self, desc: &AddressBarDesc) -> bool {
        let Some(accepted) = self.resolve_completion(desc) else {
            return false;
        };
        self.path_search.edit.set_text(&accepted);
        self.path_search.query_seq = self.path_search.query_seq.saturating_add(1);
        self.path_search.cache.invalidate();
        self.path_search.highlighted_index = None;
        self.user_selected_suggestion = false;
        self.sync_path_to_legacy();
        self.pending_events
            .push(AddressBarEvent::CompletionAccepted(accepted));
        true
    }

    fn move_dropdown_highlight(
        &mut self,
        desc: &AddressBarDesc,
        editing: bool,
        delta: isize,
    ) -> bool {
        self.sync_history_from_desc(desc);
        let visible_len = if editing
            && (!desc.completion_suggestions.is_empty()
                || (matches!(desc.path_source, SearchSource::External { .. })
                    && !self.path_search.external_items.is_empty()))
        {
            let (_, items) = self.resolve_dropdown_items(desc);
            items.len()
        } else {
            self.path_search.history.len()
        };
        if visible_len == 0 {
            return false;
        }
        if editing && self.path_search.edit.has_selection() {
            let end = self.path_search.edit.text().len();
            self.path_search.edit.set_cursor(end, false);
            self.edit_core = self.path_search.edit.clone();
        }
        self.dropdown_open = true;
        self.path_search.open = true;
        self.path_search.pointer_mode = false;
        let next = match self.dropdown_highlighted {
            None => {
                if delta >= 0 {
                    0
                } else {
                    visible_len - 1
                }
            }
            Some(curr) => {
                let clamped = curr.min(visible_len - 1) as isize;
                (clamped + delta).rem_euclid(visible_len as isize) as usize
            }
        };
        self.dropdown_highlighted = Some(next);
        self.path_search.highlighted_index = Some(next);
        self.user_selected_suggestion = true;
        true
    }

    pub fn commit_edit(&mut self) -> Vec<String> {
        self.active_pointer_drag = None;
        self.edit_origin_path = None;
        self.editing = false;
        self.dropdown_open = false;
        self.dropdown_highlighted = None;
        self.user_selected_suggestion = false;
        self.path_search.open = false;
        self.path_search.focused = false;
        self.path_search.highlighted_index = None;
        let text = self.current_edit_text().to_owned();
        self.edit_buffer = text.clone();
        self.pending_events
            .push(AddressBarEvent::PathSubmitted(text.clone()));
        text.split(['/', '\\'])
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn commit_edit_with_desc(&mut self, desc: &AddressBarDesc) -> Vec<String> {
        let segs = self.commit_edit();
        if desc.record_history && !self.edit_buffer.trim().is_empty() {
            self.push_history(self.edit_buffer.clone());
        }
        segs
    }

    pub fn cancel_edit(&mut self) {
        self.active_pointer_drag = None;
        if self.editing {
            self.editing = false;
            self.dropdown_open = false;
            self.dropdown_highlighted = None;
            self.user_selected_suggestion = false;
            self.path_search.open = false;
            self.path_search.focused = false;
            self.path_search.highlighted_index = None;
            self.dropdown_shortcut_popover.close();
            self.dropdown_footer_keyboard_rect = Rect::ZERO;
            if let Some(origin) = self.edit_origin_path.take() {
                self.path_search.edit.set_text(&origin);
                self.edit_core = self.path_search.edit.clone();
                self.edit_buffer = origin;
            }
            self.pending_events.push(AddressBarEvent::EditCancelled);
        }
    }

    pub fn handle_blur(&mut self) {
        self.active_pointer_drag = None;
        self.cancel_edit();
        self.search_focused = false;
        self.inline_search.focused = false;
        self.inline_search.open = false;
        self.dropdown_open = false;
        self.dropdown_highlighted = None;
        self.user_selected_suggestion = false;
        self.path_search.open = false;
        self.path_search.focused = false;
        self.path_search.highlighted_index = None;
        self.dropdown_shortcut_popover.close();
        self.dropdown_footer_keyboard_rect = Rect::ZERO;
        self.close_breadcrumb_dropdown();
    }

    pub fn clear_search(&mut self) -> bool {
        self.sync_legacy_to_inline();
        if self.inline_search.edit.text().is_empty() {
            return false;
        }
        let layout = AddressBarLayout {
            back_rect: None,
            forward_rect: None,
            up_rect: None,
            refresh_rect: None,
            address_rect: Rect::ZERO,
            root_icon_rect: Rect::ZERO,
            root_chevron_rect: None,
            overflow_count: 0,
            overflow_rect: None,
            segments: Vec::new(),
            edit_trigger_rect: Rect::ZERO,
            edit_clear_rect: None,
            history_dropdown_rect: None,
            search_rect: Some(Rect::new(0.0, 0.0, 240.0, ADDRESS_BAR_HEIGHT)),
            search_collapsed: false,
            search_icon_rect: None,
            search_clear_rect: None,
        };
        let sb_desc = SearchBoxDesc::new(layout.search_rect.unwrap_or(Rect::ZERO))
            .with_mode(SearchBoxMode::InlineFilter)
            .with_collapse_below_width(None);
        let outcome = reduce_search_box(
            &sb_desc,
            &mut self.inline_search,
            &SearchBoxEvent::ClickClear,
        );
        self.sync_inline_to_legacy();
        if outcome.query_changed {
            self.pending_events
                .push(AddressBarEvent::SearchChanged(String::new()));
            true
        } else {
            false
        }
    }

    pub fn handle_pointer_move(&mut self, desc: &AddressBarDesc, pos: Vec2) -> bool {
        self.sync_history_from_desc(desc);
        let hit = self.hit_test(desc, pos);
        self.hovered_hit = hit;
        if self.dropdown_open {
            if let Some(AddressBarHitKind::DropdownItem(idx)) = hit {
                let layout = compute_layout(desc);
                let sb_desc = desc.path_search_desc(&layout);
                let prev_pos = self.path_search.last_pointer_pos;
                if let Some(last) = prev_pos {
                    let delta = pos - last;
                    if delta.x * delta.x + delta.y * delta.y
                        <= crate::search_box::SEARCH_BOX_POINTER_DEADZONE_PX
                            * crate::search_box::SEARCH_BOX_POINTER_DEADZONE_PX
                    {
                        return false;
                    }
                }
                self.path_search.last_pointer_pos = Some(pos);
                self.path_search.pointer_mode = true;
                let _ = sb_desc;
                self.dropdown_highlighted = Some(idx);
                self.path_search.highlighted_index = Some(idx);
                self.user_selected_suggestion = true;
                return true;
            }
        }
        false
    }

    #[must_use]
    pub fn hit_test(&self, desc: &AddressBarDesc, point: Vec2) -> Option<AddressBarHitKind> {
        let layout = compute_layout(desc);
        if let Some(bdd) = layout.compute_breadcrumb_dropdown_layout_for_state(desc, self)
            && bdd.popup_rect.contains_point(point)
        {
            if bdd
                .search_box_rect
                .is_some_and(|sb_r| sb_r.contains_point(point))
            {
                return Some(AddressBarHitKind::BreadcrumbDropdownSearchBox);
            }
            for &(item_idx, row_r) in &bdd.visible_items {
                if row_r.contains_point(point) {
                    return Some(AddressBarHitKind::BreadcrumbDropdownItem(item_idx));
                }
            }
            return None;
        }
        if let Some((mode, count)) = self.active_dropdown_info(desc) {
            if let Some(dd) =
                layout.compute_dropdown_layout_for_count(desc, mode, count, self.dropdown_open)
            {
                if dd.popup_rect.contains_point(point) {
                    for (idx, row_r) in dd.item_rects.iter().enumerate() {
                        if dd.mode == AddressBarDropdownMode::History
                            && dropdown_history_delete_rect(*row_r).contains_point(point)
                        {
                            return Some(AddressBarHitKind::DropdownHistoryDelete(idx));
                        }
                        if row_r.contains_point(point) {
                            return Some(AddressBarHitKind::DropdownItem(idx));
                        }
                    }
                }
            }
        }
        if layout.back_rect.is_some_and(|r| r.contains_point(point)) {
            return Some(AddressBarHitKind::NavBack);
        }
        if layout.forward_rect.is_some_and(|r| r.contains_point(point)) {
            return Some(AddressBarHitKind::NavForward);
        }
        if layout.up_rect.is_some_and(|r| r.contains_point(point)) {
            return Some(AddressBarHitKind::NavUp);
        }
        if layout.refresh_rect.is_some_and(|r| r.contains_point(point)) {
            return Some(AddressBarHitKind::Refresh);
        }
        if let Some(sr) = layout.search_rect {
            if sr.contains_point(point) {
                if !layout.search_collapsed
                    && !self.search_core.text().is_empty()
                    && layout
                        .search_clear_rect
                        .is_some_and(|cr| cr.contains_point(point))
                {
                    return Some(AddressBarHitKind::SearchClear);
                }
                return Some(AddressBarHitKind::SearchBox);
            }
        }
        if layout.address_rect.contains_point(point) {
            if layout
                .history_dropdown_rect
                .is_some_and(|r| r.contains_point(point))
            {
                return Some(AddressBarHitKind::HistoryDropdownButton);
            }
            if self.editing {
                if !self.current_edit_text().is_empty()
                    && layout
                        .edit_clear_rect
                        .is_some_and(|r| r.contains_point(point))
                {
                    return Some(AddressBarHitKind::EditClear);
                }
                return Some(AddressBarHitKind::EditTrigger);
            }
            if layout
                .root_chevron_rect
                .is_some_and(|r| r.contains_point(point))
            {
                return Some(AddressBarHitKind::RootChevron);
            }
            if layout
                .overflow_rect
                .is_some_and(|r| r.contains_point(point))
            {
                return Some(AddressBarHitKind::OverflowButton);
            }
            for seg in &layout.segments {
                if seg.chevron_rect.is_some_and(|r| r.contains_point(point)) {
                    return Some(AddressBarHitKind::SegmentChevron(seg.index));
                }
                if seg.label_rect.contains_point(point) {
                    return Some(AddressBarHitKind::Segment(seg.index));
                }
            }
            return Some(AddressBarHitKind::EditTrigger);
        }
        None
    }

    pub fn handle_click(&mut self, desc: &AddressBarDesc, point: Vec2) -> bool {
        self.handle_click_at(desc, point, 0)
    }

    pub fn handle_click_at(&mut self, desc: &AddressBarDesc, point: Vec2, now_ms: u64) -> bool {
        self.can_go_back = desc.can_go_back;
        self.can_go_forward = desc.can_go_forward;
        self.can_go_up = desc.can_go_up;
        self.sync_history_from_desc(desc);

        let layout = compute_layout(desc);
        let hit = self.hit_test(desc, point);
        if hit.is_none()
            && (layout
                .compute_breadcrumb_dropdown_layout_for_state(desc, self)
                .is_some_and(|bdd| bdd.popup_rect.contains_point(point))
                || self
                    .active_dropdown_info(desc)
                    .is_some_and(|(mode, count)| {
                        layout
                            .compute_dropdown_layout_for_count(
                                desc,
                                mode,
                                count,
                                self.dropdown_open,
                            )
                            .is_some_and(|dd| dd.popup_rect.contains_point(point))
                    }))
        {
            return true;
        }
        match hit {
            Some(AddressBarHitKind::NavBack) => {
                if !desc.can_go_back {
                    return false;
                }
                self.close_dropdown();
                self.close_breadcrumb_dropdown();
                self.pending_events.push(AddressBarEvent::NavigateBack);
                true
            }
            Some(AddressBarHitKind::NavForward) => {
                if !desc.can_go_forward {
                    return false;
                }
                self.close_dropdown();
                self.close_breadcrumb_dropdown();
                self.pending_events.push(AddressBarEvent::NavigateForward);
                true
            }
            Some(AddressBarHitKind::NavUp) => {
                if !desc.can_go_up {
                    return false;
                }
                self.close_dropdown();
                self.close_breadcrumb_dropdown();
                self.pending_events.push(AddressBarEvent::NavigateUp);
                true
            }
            Some(AddressBarHitKind::Refresh) => {
                self.close_dropdown();
                self.close_breadcrumb_dropdown();
                self.pending_events.push(AddressBarEvent::Refresh);
                true
            }
            Some(AddressBarHitKind::RootChevron) => {
                if let Some(rc_r) = layout.root_chevron_rect {
                    if self.breadcrumb_dropdown_anchor == Some(BreadcrumbDropdownAnchor::Root) {
                        self.close_breadcrumb_dropdown();
                        return true;
                    }
                    self.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);
                    self.pending_events
                        .push(AddressBarEvent::RootChevronDropdown {
                            anchor_rect: rect_to_i32(rc_r),
                        });
                    return true;
                }
                false
            }
            Some(AddressBarHitKind::OverflowButton) => {
                if let (Some(ov_r), Some(first)) = (layout.overflow_rect, desc.segments.first()) {
                    if self.breadcrumb_dropdown_anchor == Some(BreadcrumbDropdownAnchor::Overflow) {
                        self.close_breadcrumb_dropdown();
                        return true;
                    }
                    self.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Overflow);
                    self.pending_events
                        .push(AddressBarEvent::SubfolderMenuRequested {
                            index: 0,
                            path: first.path.clone(),
                            anchor_rect: rect_to_i32(ov_r),
                        });
                    return true;
                }
                false
            }
            Some(AddressBarHitKind::Segment(index)) => {
                if let Some(seg) = desc.segments.get(index) {
                    self.close_dropdown();
                    self.close_breadcrumb_dropdown();
                    self.pending_events.push(AddressBarEvent::SegmentClicked {
                        index,
                        path: seg.path.clone(),
                    });
                    return true;
                }
                false
            }
            Some(AddressBarHitKind::SegmentChevron(index)) => {
                if let (Some(seg), Some(seg_layout)) = (
                    desc.segments.get(index),
                    layout.segments.iter().find(|s| s.index == index),
                ) {
                    if let Some(chev_r) = seg_layout.chevron_rect {
                        let target_anchor = BreadcrumbDropdownAnchor::Segment(index);
                        if self.breadcrumb_dropdown_anchor == Some(target_anchor) {
                            self.close_breadcrumb_dropdown();
                            return true;
                        }
                        self.open_breadcrumb_dropdown(target_anchor);
                        self.pending_events
                            .push(AddressBarEvent::SubfolderMenuRequested {
                                index,
                                path: seg.path.clone(),
                                anchor_rect: rect_to_i32(chev_r),
                            });
                        return true;
                    }
                }
                false
            }
            Some(AddressBarHitKind::BreadcrumbDropdownSearchBox) => true,
            Some(AddressBarHitKind::BreadcrumbDropdownItem(index)) => {
                if let (Some(anchor), Some(item)) = (
                    self.breadcrumb_dropdown_anchor,
                    desc.breadcrumb_dropdown_items.get(index),
                ) {
                    let path = item.path.clone();
                    self.close_breadcrumb_dropdown();
                    self.pending_events
                        .push(AddressBarEvent::BreadcrumbDropdownItemSelected {
                            anchor,
                            index,
                            path,
                        });
                    return true;
                }
                false
            }
            Some(AddressBarHitKind::EditTrigger) => {
                if !self.editing {
                    self.begin_edit(&desc.full_path());
                }
                true
            }
            Some(AddressBarHitKind::EditClear) => self.clear_edit(),
            Some(AddressBarHitKind::HistoryDropdownButton) => {
                self.close_breadcrumb_dropdown();
                self.search_focused = false;
                self.inline_search.focused = false;
                self.dropdown_open = !self.dropdown_open;
                self.path_search.open = self.dropdown_open;
                self.dropdown_highlighted = None;
                self.path_search.highlighted_index = None;
                self.user_selected_suggestion = false;
                self.pending_events
                    .push(AddressBarEvent::HistoryDropdownToggled(self.dropdown_open));
                true
            }
            Some(AddressBarHitKind::DropdownHistoryDelete(index)) => {
                self.delete_history_at(desc, index)
            }
            Some(AddressBarHitKind::DropdownItem(index)) => {
                let (mode, items) = self.resolve_dropdown_items(desc);
                if let (Some(mode), Some(entry)) = (mode, items.get(index)) {
                    let path = entry.item.title.clone();
                    self.user_selected_suggestion = true;
                    match mode {
                        AddressBarDropdownMode::History => {
                            self.editing = false;
                            self.dropdown_open = false;
                            self.dropdown_highlighted = None;
                            self.user_selected_suggestion = false;
                            self.path_search.open = false;
                            self.path_search.focused = false;
                            self.path_search.highlighted_index = None;
                            self.path_search.edit.set_text(&path);
                            if desc.record_history && desc.history_paths.is_empty() {
                                self.push_history(path.clone());
                            }
                            self.sync_path_to_legacy();
                            self.pending_events
                                .push(AddressBarEvent::HistorySelected { index, path });
                            return true;
                        }
                        AddressBarDropdownMode::Completion => {
                            self.path_search.edit.set_text(&path);
                            self.path_search.query_seq =
                                self.path_search.query_seq.saturating_add(1);
                            self.path_search.cache.invalidate();
                            self.path_search.highlighted_index = None;
                            self.user_selected_suggestion = false;
                            self.sync_path_to_legacy();
                            self.pending_events
                                .push(AddressBarEvent::CompletionAccepted(path));
                            return true;
                        }
                    }
                }
                false
            }
            Some(AddressBarHitKind::SearchClear) => self.clear_search(),
            Some(AddressBarHitKind::SearchBox) => {
                let was_editing = self.editing;
                self.cancel_edit();
                self.close_dropdown();
                self.close_breadcrumb_dropdown();
                if was_editing {
                    self.inline_search.last_outside_dismiss_ms = None;
                }
                if let Some(sb_desc) = desc.inline_search_desc(&layout) {
                    let _ = reduce_search_box(
                        &sb_desc,
                        &mut self.inline_search,
                        &SearchBoxEvent::ClickTrigger { now_ms },
                    );
                }
                self.inline_search.focused = true;
                self.sync_inline_to_legacy();
                true
            }
            None => {
                let was_active = self.editing
                    || self.search_focused
                    || self.dropdown_open
                    || self.breadcrumb_dropdown_anchor.is_some();
                self.handle_blur();
                was_active
            }
        }
    }

    pub fn handle_key(&mut self, desc: &AddressBarDesc, chord: KeyChord) -> bool {
        self.handle_key_with_outcome(desc, chord).handled
    }

    pub fn handle_command(
        &mut self,
        desc: &AddressBarDesc,
        id: &unbound_input::CommandId,
    ) -> AddressBarKeyOutcome {
        use unbound_input::commands::builtin_commands;
        self.sync_history_from_desc(desc);
        match id.as_str() {
            builtin_commands::ADDRESS_BAR_FOCUS => {
                self.begin_edit(&desc.full_path());
                return AddressBarKeyOutcome::from_handled(true);
            }
            builtin_commands::FIND_OPEN if self.breadcrumb_dropdown_anchor.is_some() => {
                self.breadcrumb_dropdown_search_open = true;
                self.breadcrumb_dropdown_search_core.select_all();
                return AddressBarKeyOutcome::from_handled(true);
            }
            builtin_commands::ADDRESS_BAR_NEXT_CANDIDATE => {
                if self.editing {
                    self.sync_legacy_to_path();
                    return AddressBarKeyOutcome::from_handled(
                        self.move_dropdown_highlight(desc, true, 1),
                    );
                }
                if self.breadcrumb_dropdown_anchor.is_some() {
                    return AddressBarKeyOutcome::from_handled(
                        self.move_breadcrumb_dropdown_highlight(desc, 1),
                    );
                }
                if self.dropdown_open {
                    return AddressBarKeyOutcome::from_handled(
                        self.move_dropdown_highlight(desc, false, 1),
                    );
                }
                return AddressBarKeyOutcome::default();
            }
            builtin_commands::ADDRESS_BAR_PREV_CANDIDATE => {
                if self.editing {
                    self.sync_legacy_to_path();
                    return AddressBarKeyOutcome::from_handled(
                        self.move_dropdown_highlight(desc, true, -1),
                    );
                }
                if self.breadcrumb_dropdown_anchor.is_some() {
                    return AddressBarKeyOutcome::from_handled(
                        self.move_breadcrumb_dropdown_highlight(desc, -1),
                    );
                }
                if self.dropdown_open {
                    return AddressBarKeyOutcome::from_handled(
                        self.move_dropdown_highlight(desc, false, -1),
                    );
                }
                return AddressBarKeyOutcome::default();
            }
            builtin_commands::ADDRESS_BAR_DELETE_HISTORY => {
                if self.editing && self.dropdown_open {
                    self.sync_legacy_to_path();
                    if let Some(idx) = self.dropdown_highlighted {
                        let (mode, _) = self.resolve_dropdown_items(desc);
                        if mode == Some(AddressBarDropdownMode::History)
                            && self.delete_history_at(desc, idx)
                        {
                            return AddressBarKeyOutcome::from_handled(true);
                        }
                    }
                    return AddressBarKeyOutcome::default();
                }
                if self.dropdown_open {
                    if let Some(idx) = self.dropdown_highlighted {
                        if self.delete_history_at(desc, idx) {
                            return AddressBarKeyOutcome::from_handled(true);
                        }
                    }
                }
                return AddressBarKeyOutcome::default();
            }
            builtin_commands::TEXT_PASTE => {
                if self.editing
                    || self.search_focused
                    || (self.breadcrumb_dropdown_anchor.is_some()
                        && self.breadcrumb_dropdown_search_open)
                {
                    return AddressBarKeyOutcome {
                        handled: true,
                        paste_requested: true,
                        ..AddressBarKeyOutcome::default()
                    };
                }
                return AddressBarKeyOutcome::default();
            }
            _ => {}
        }

        if let Some(text_ev) = TextInputEvent::from_command(id, None) {
            if self.editing {
                self.sync_legacy_to_path();
                let outcome = self.handle_text_event(desc, &text_ev);
                return AddressBarKeyOutcome::from_text_outcome(outcome);
            }
            if self.search_focused {
                self.sync_legacy_to_inline();
                let outcome = self.handle_text_event(desc, &text_ev);
                return AddressBarKeyOutcome::from_text_outcome(outcome);
            }
            if self.breadcrumb_dropdown_anchor.is_some() && self.breadcrumb_dropdown_search_open {
                let outcome = self.handle_text_event(desc, &text_ev);
                return AddressBarKeyOutcome::from_text_outcome(outcome);
            }
        }
        AddressBarKeyOutcome::default()
    }

    pub fn handle_key_with_outcome(
        &mut self,
        desc: &AddressBarDesc,
        chord: KeyChord,
    ) -> AddressBarKeyOutcome {
        self.sync_history_from_desc(desc);

        if self.editing {
            self.sync_legacy_to_path();
            match chord.key {
                KeyName::Named("Tab") if !chord.ctrl && !chord.alt && !chord.meta => {
                    return AddressBarKeyOutcome::from_handled(self.accept_completion(desc));
                }
                KeyName::Named("ArrowRight")
                    if !chord.ctrl && !chord.alt && !chord.meta && !chord.shift =>
                {
                    if self.path_search.edit.cursor() == self.path_search.edit.text().len()
                        && self.inline_ghost_suffix(desc).is_some()
                    {
                        return AddressBarKeyOutcome::from_handled(self.accept_completion(desc));
                    }
                    if let Some(ev) = chord_to_text_event(chord) {
                        let outcome = self.handle_text_event(desc, &ev);
                        return AddressBarKeyOutcome::from_text_outcome(outcome);
                    }
                }
                KeyName::Named("ArrowDown") if !chord.ctrl && !chord.alt && !chord.meta => {
                    if self.move_dropdown_highlight(desc, true, 1) {
                        return AddressBarKeyOutcome::from_handled(true);
                    }
                }
                KeyName::Named("ArrowUp") if !chord.ctrl && !chord.alt && !chord.meta => {
                    if self.move_dropdown_highlight(desc, true, -1) {
                        return AddressBarKeyOutcome::from_handled(true);
                    }
                }

                KeyName::Named("Enter") => {
                    if self.edit_core.preedit().is_some() || self.path_search.is_composing() {
                        return AddressBarKeyOutcome::default();
                    }
                    if self.user_selected_suggestion && self.dropdown_open {
                        if let Some(idx) = self.dropdown_highlighted {
                            let (mode, items) = self.resolve_dropdown_items(desc);
                            if let (Some(mode), Some(entry)) = (mode, items.get(idx)) {
                                let path = entry.item.title.clone();
                                self.active_pointer_drag = None;
                                self.editing = false;
                                self.dropdown_open = false;
                                self.dropdown_highlighted = None;
                                self.user_selected_suggestion = false;
                                self.path_search.open = false;
                                self.path_search.focused = false;
                                self.path_search.highlighted_index = None;
                                self.path_search.edit.set_text(&path);
                                if desc.record_history && desc.history_paths.is_empty() {
                                    self.push_history(path.clone());
                                }
                                self.sync_path_to_legacy();
                                match mode {
                                    AddressBarDropdownMode::History => {
                                        self.pending_events.push(
                                            AddressBarEvent::HistorySelected { index: idx, path },
                                        );
                                    }
                                    AddressBarDropdownMode::Completion => {
                                        self.pending_events
                                            .push(AddressBarEvent::PathSubmitted(path));
                                    }
                                }
                                return AddressBarKeyOutcome::from_handled(true);
                            }
                        }
                    }
                    self.commit_edit_with_desc(desc);
                    return AddressBarKeyOutcome::from_handled(true);
                }
                KeyName::Named("Escape") => {
                    if self.dropdown_open && self.active_dropdown_info(desc).is_some() {
                        self.close_dropdown();
                        self.pending_events
                            .push(AddressBarEvent::HistoryDropdownToggled(false));
                        return AddressBarKeyOutcome::from_handled(true);
                    }
                    self.cancel_edit();
                    return AddressBarKeyOutcome::from_handled(true);
                }
                _ => {
                    if let Some(ev) = chord_to_text_event(chord) {
                        let outcome = self.handle_text_event(desc, &ev);
                        return AddressBarKeyOutcome::from_text_outcome(outcome);
                    }
                }
            }
            return AddressBarKeyOutcome::default();
        }

        if let Some(anchor) = self.breadcrumb_dropdown_anchor {
            match chord.key {
                KeyName::Named("ArrowDown") if !chord.ctrl && !chord.alt && !chord.meta => {
                    return AddressBarKeyOutcome::from_handled(
                        self.move_breadcrumb_dropdown_highlight(desc, 1),
                    );
                }
                KeyName::Named("ArrowUp") if !chord.ctrl && !chord.alt && !chord.meta => {
                    return AddressBarKeyOutcome::from_handled(
                        self.move_breadcrumb_dropdown_highlight(desc, -1),
                    );
                }
                KeyName::Named("Enter") => {
                    if self.breadcrumb_dropdown_search_core.preedit().is_some() {
                        return AddressBarKeyOutcome::default();
                    }
                    let resolved = self.resolve_breadcrumb_dropdown_items(desc);
                    let target_idx = self
                        .breadcrumb_dropdown_highlighted
                        .filter(|hi| resolved.iter().any(|r| r.original_index == *hi))
                        .or_else(|| {
                            self.is_breadcrumb_dropdown_filtering()
                                .then(|| resolved.first().map(|r| r.original_index))
                                .flatten()
                        });
                    if let Some(idx) = target_idx
                        && let Some(item) = desc.breadcrumb_dropdown_items.get(idx)
                    {
                        let path = item.path.clone();
                        self.close_breadcrumb_dropdown();
                        self.pending_events
                            .push(AddressBarEvent::BreadcrumbDropdownItemSelected {
                                anchor,
                                index: idx,
                                path,
                            });
                        return AddressBarKeyOutcome::from_handled(true);
                    }
                    return AddressBarKeyOutcome::from_handled(
                        self.breadcrumb_dropdown_search_open,
                    );
                }
                KeyName::Named("Escape") => {
                    if self.breadcrumb_dropdown_search_core.preedit().is_some() {
                        let _ = reduce_text_input(
                            &TextInputDesc::new(Rect::ZERO),
                            &mut self.breadcrumb_dropdown_search_core,
                            &TextInputEvent::ImeCancel,
                        );
                        self.sync_breadcrumb_dropdown_after_query_change(desc);
                        return AddressBarKeyOutcome::from_handled(true);
                    }
                    if self.breadcrumb_dropdown_search_open
                        || !self.breadcrumb_dropdown_search_core.text().is_empty()
                    {
                        self.hide_breadcrumb_dropdown_search();
                        return AddressBarKeyOutcome::from_handled(true);
                    }
                    return AddressBarKeyOutcome::from_handled(self.close_breadcrumb_dropdown());
                }
                KeyName::Char(ch)
                    if !chord.ctrl && !chord.alt && !chord.meta && !ch.is_control() =>
                {
                    let ev = TextInputEvent::Insert(ch.to_string());
                    let outcome = self.handle_text_event(desc, &ev);
                    let mut key_out = AddressBarKeyOutcome::from_text_outcome(outcome);
                    key_out.handled = true;
                    return key_out;
                }
                _ if self.breadcrumb_dropdown_search_open => {
                    if let Some(ev) = chord_to_text_event(chord) {
                        let was_backspace = matches!(
                            ev,
                            TextInputEvent::Backspace | TextInputEvent::DeleteWordBack
                        );
                        let outcome = self.handle_text_event(desc, &ev);
                        let mut key_out = AddressBarKeyOutcome::from_text_outcome(outcome);
                        if was_backspace && !self.breadcrumb_dropdown_search_open {
                            key_out.handled = true;
                        }
                        return key_out;
                    }
                }
                _ => {}
            }
        }

        if self.dropdown_open {
            match chord.key {
                KeyName::Named("ArrowDown") if !chord.ctrl && !chord.alt && !chord.meta => {
                    return AddressBarKeyOutcome::from_handled(
                        self.move_dropdown_highlight(desc, false, 1),
                    );
                }
                KeyName::Named("ArrowUp") if !chord.ctrl && !chord.alt && !chord.meta => {
                    return AddressBarKeyOutcome::from_handled(
                        self.move_dropdown_highlight(desc, false, -1),
                    );
                }

                KeyName::Named("Enter") => {
                    if let Some(idx) = self.dropdown_highlighted {
                        let (_, items) = self.resolve_dropdown_items(desc);
                        if let Some(entry) = items.get(idx) {
                            let path = entry.item.title.clone();
                            self.dropdown_open = false;
                            self.dropdown_highlighted = None;
                            self.user_selected_suggestion = false;
                            self.path_search.open = false;
                            self.path_search.highlighted_index = None;
                            self.path_search.edit.set_text(&path);
                            if desc.record_history && desc.history_paths.is_empty() {
                                self.push_history(path.clone());
                            }
                            self.sync_path_to_legacy();
                            self.pending_events
                                .push(AddressBarEvent::HistorySelected { index: idx, path });
                            return AddressBarKeyOutcome::from_handled(true);
                        }
                    }
                }
                KeyName::Named("Escape") => {
                    self.close_dropdown();
                    self.pending_events
                        .push(AddressBarEvent::HistoryDropdownToggled(false));
                    return AddressBarKeyOutcome::from_handled(true);
                }
                _ => {}
            }
        }

        if self.search_focused {
            self.sync_legacy_to_inline();
            match chord.key {
                KeyName::Named("Enter") => {
                    if self.inline_search.is_composing() || self.search_core.preedit().is_some() {
                        return AddressBarKeyOutcome::default();
                    }
                    self.pending_events.push(AddressBarEvent::SearchSubmitted(
                        self.inline_search.query().to_owned(),
                    ));
                    return AddressBarKeyOutcome::from_handled(true);
                }
                KeyName::Named("Escape") => {
                    let layout = compute_layout(desc);
                    if let Some(sb_desc) = desc.inline_search_desc(&layout) {
                        let outcome = reduce_search_box(
                            &sb_desc,
                            &mut self.inline_search,
                            &SearchBoxEvent::Key {
                                key: SearchBoxKey::Escape,
                                ctrl: false,
                                alt: false,
                                shift: false,
                            },
                        );
                        self.sync_inline_to_legacy();
                        if outcome.query_changed {
                            self.pending_events
                                .push(AddressBarEvent::SearchChanged(String::new()));
                        }
                        return AddressBarKeyOutcome::from_handled(outcome.handled);
                    }
                    self.search_focused = false;
                    self.inline_search.focused = false;
                    return AddressBarKeyOutcome::from_handled(true);
                }
                _ => {
                    if let Some(ev) = chord_to_text_event(chord) {
                        let outcome = self.handle_text_event(desc, &ev);
                        return AddressBarKeyOutcome::from_text_outcome(outcome);
                    }
                }
            }
        }

        AddressBarKeyOutcome::default()
    }

    #[must_use]
    pub const fn is_pointer_dragging_text(&self) -> bool {
        self.active_pointer_drag.is_some()
    }

    pub fn handle_pointer_down_with_measure<F>(
        &mut self,
        desc: &AddressBarDesc,
        point: Vec2,
        click_count: u8,
        shift: bool,
        now_ms: u64,
        mut measure_width: F,
    ) -> bool
    where
        F: FnMut(&str) -> f32,
    {
        let _ = now_ms;
        let layout = compute_layout(desc);
        let hit = self.hit_test(desc, point);

        if self.editing && hit == Some(AddressBarHitKind::EditTrigger) {
            self.sync_legacy_to_path();
            let text = self.path_search.edit.text().to_owned();
            let text_rect = layout.edit_text_rect(!text.is_empty());
            let local_x = point.x - text_rect.origin.x + self.edit_core.scroll_x();
            let offset = byte_offset_for_x(&text, local_x, &mut measure_width);
            if click_count >= 3 {
                self.active_pointer_drag = None;
                let _ = self.handle_text_event(desc, &TextInputEvent::TripleClick);
            } else if click_count == 2 {
                self.active_pointer_drag = None;
                let _ = self.handle_text_event(desc, &TextInputEvent::DoubleClick { offset });
            } else if shift {
                self.active_pointer_drag = None;
                self.path_search.edit.set_cursor(offset, true);
                self.sync_path_to_legacy();
            } else {
                let _ = self.handle_text_event(desc, &TextInputEvent::PointerDown { offset });
                self.active_pointer_drag = Some(AddressBarPointerDragTarget::EditPath);
            }
            return true;
        }

        if self.search_focused
            && !layout.search_collapsed
            && hit == Some(AddressBarHitKind::SearchBox)
        {
            self.sync_legacy_to_inline();
            let text = self.inline_search.edit.text().to_owned();
            let Some(text_rect) = layout.search_text_rect(!text.is_empty()) else {
                return false;
            };
            let local_x = point.x - text_rect.origin.x + self.search_core.scroll_x();
            let offset = byte_offset_for_x(&text, local_x, &mut measure_width);
            if click_count >= 3 {
                self.active_pointer_drag = None;
                let _ = self.handle_text_event(desc, &TextInputEvent::TripleClick);
            } else if click_count == 2 {
                self.active_pointer_drag = None;
                let _ = self.handle_text_event(desc, &TextInputEvent::DoubleClick { offset });
            } else if shift {
                self.active_pointer_drag = None;
                self.inline_search.edit.set_cursor(offset, true);
                self.sync_inline_to_legacy();
            } else {
                let _ = self.handle_text_event(desc, &TextInputEvent::PointerDown { offset });
                self.active_pointer_drag = Some(AddressBarPointerDragTarget::InlineSearch);
            }
            return true;
        }

        false
    }

    pub fn handle_pointer_drag_with_measure<F>(
        &mut self,
        desc: &AddressBarDesc,
        point: Vec2,
        mut measure_width: F,
    ) -> bool
    where
        F: FnMut(&str) -> f32,
    {
        let Some(target) = self.active_pointer_drag else {
            return false;
        };
        let layout = compute_layout(desc);
        match target {
            AddressBarPointerDragTarget::EditPath => {
                if !self.editing {
                    self.active_pointer_drag = None;
                    return false;
                }
                self.sync_legacy_to_path();
                let text = self.path_search.edit.text().to_owned();
                let text_rect = layout.edit_text_rect(!text.is_empty());
                let local_x = point.x - text_rect.origin.x + self.edit_core.scroll_x();
                let offset = byte_offset_for_x(&text, local_x, &mut measure_width);
                let _ = self.handle_text_event(desc, &TextInputEvent::PointerDrag { offset });
                true
            }
            AddressBarPointerDragTarget::InlineSearch => {
                if !self.search_focused || layout.search_collapsed {
                    self.active_pointer_drag = None;
                    return false;
                }
                self.sync_legacy_to_inline();
                let text = self.inline_search.edit.text().to_owned();
                let Some(text_rect) = layout.search_text_rect(!text.is_empty()) else {
                    self.active_pointer_drag = None;
                    return false;
                };
                let local_x = point.x - text_rect.origin.x + self.search_core.scroll_x();
                let offset = byte_offset_for_x(&text, local_x, &mut measure_width);
                let _ = self.handle_text_event(desc, &TextInputEvent::PointerDrag { offset });
                true
            }
        }
    }

    pub fn handle_pointer_up(&mut self) -> bool {
        let Some(target) = self.active_pointer_drag.take() else {
            return false;
        };
        let dummy_desc = TextInputDesc::new(Rect::ZERO);
        match target {
            AddressBarPointerDragTarget::EditPath => {
                self.sync_legacy_to_path();
                let _ = reduce_text_input(
                    &dummy_desc,
                    &mut self.path_search.edit,
                    &TextInputEvent::PointerUp,
                );
                self.sync_path_to_legacy();
            }
            AddressBarPointerDragTarget::InlineSearch => {
                self.sync_legacy_to_inline();
                let _ = reduce_text_input(
                    &dummy_desc,
                    &mut self.inline_search.edit,
                    &TextInputEvent::PointerUp,
                );
                self.sync_inline_to_legacy();
            }
        }
        true
    }

    pub fn handle_pointer_down(
        &mut self,
        desc: &AddressBarDesc,
        point: Vec2,
        click_count: u8,
        shift: bool,
        now_ms: u64,
    ) -> bool {
        self.handle_pointer_down_with_measure(desc, point, click_count, shift, now_ms, |s| {
            estimate_address_bar_text_width(s, ADDRESS_BAR_FONT_SIZE)
        })
    }

    pub fn handle_pointer_drag(&mut self, desc: &AddressBarDesc, point: Vec2) -> bool {
        self.handle_pointer_drag_with_measure(desc, point, |s| {
            estimate_address_bar_text_width(s, ADDRESS_BAR_FONT_SIZE)
        })
    }

    pub fn handle_text_event(
        &mut self,
        desc: &AddressBarDesc,
        event: &TextInputEvent,
    ) -> TextInputOutcome {
        if self.editing {
            self.sync_legacy_to_path();
            let layout = compute_layout(desc);
            let sb_desc = desc.path_search_desc(&layout);
            let outcome = reduce_search_box(
                &sb_desc,
                &mut self.path_search,
                &SearchBoxEvent::Text(event.clone()),
            );
            if outcome.query_changed {
                self.user_selected_suggestion = false;
                self.path_search.highlighted_index = None;
                self.path_search.open = true;
            }
            self.sync_path_to_legacy();
            return outcome.text_outcome;
        }
        if self.search_focused {
            self.sync_legacy_to_inline();
            let layout = compute_layout(desc);
            let sb_desc = desc.inline_search_desc(&layout).unwrap_or_else(|| {
                SearchBoxDesc::new(desc.rect).with_mode(SearchBoxMode::InlineFilter)
            });
            let outcome = reduce_search_box(
                &sb_desc,
                &mut self.inline_search,
                &SearchBoxEvent::Text(event.clone()),
            );
            if outcome.query_changed {
                self.pending_events.push(AddressBarEvent::SearchChanged(
                    self.inline_search.query().to_owned(),
                ));
            }
            self.sync_inline_to_legacy();
            return outcome.text_outcome;
        }
        if self.breadcrumb_dropdown_anchor.is_some() {
            if !self.breadcrumb_dropdown_search_open {
                let should_open = match event {
                    TextInputEvent::Insert(s) | TextInputEvent::Paste(s) => {
                        !s.is_empty() && s.chars().any(|c| !c.is_control())
                    }
                    TextInputEvent::ImePreedit { text, .. }
                    | TextInputEvent::ImeCommit { text } => !text.is_empty(),
                    _ => false,
                };
                if !should_open {
                    return TextInputOutcome::default();
                }
                self.breadcrumb_dropdown_search_open = true;
            }
            let prev_text = self.breadcrumb_dropdown_search_core.text().to_owned();
            let prev_preedit = self.breadcrumb_dropdown_search_core.preedit();
            let outcome = reduce_text_input(
                &TextInputDesc::new(Rect::ZERO),
                &mut self.breadcrumb_dropdown_search_core,
                event,
            );
            let is_backspace_like = matches!(
                event,
                TextInputEvent::Backspace | TextInputEvent::DeleteWordBack
            );
            if is_backspace_like
                && self.breadcrumb_dropdown_search_core.text().is_empty()
                && self.breadcrumb_dropdown_search_core.preedit().is_none()
            {
                self.hide_breadcrumb_dropdown_search();
                return TextInputOutcome {
                    changed: true,
                    ..outcome
                };
            }
            if prev_text != self.breadcrumb_dropdown_search_core.text()
                || prev_preedit != self.breadcrumb_dropdown_search_core.preedit()
            {
                self.sync_breadcrumb_dropdown_after_query_change(desc);
            }
            return outcome;
        }
        TextInputOutcome::default()
    }
}

#[must_use]
pub const fn address_bar_sub_node(node: u64, kind: AddressBarHitKind) -> u64 {
    let salt: u64 = match kind {
        AddressBarHitKind::NavBack => 0x4142_0001,
        AddressBarHitKind::NavForward => 0x4142_0002,
        AddressBarHitKind::NavUp => 0x4142_0003,
        AddressBarHitKind::Refresh => 0x4142_0004,
        AddressBarHitKind::RootChevron => 0x4142_0009,
        AddressBarHitKind::OverflowButton => 0x4142_0005,
        AddressBarHitKind::EditTrigger => 0x4142_0006,
        AddressBarHitKind::SearchBox => 0x4142_0007,
        AddressBarHitKind::SearchClear => 0x4142_0008,
        AddressBarHitKind::EditClear => 0x4142_000A,
        AddressBarHitKind::HistoryDropdownButton => 0x4142_000B,
        AddressBarHitKind::Segment(idx) => 0x4142_1000 + idx as u64,
        AddressBarHitKind::SegmentChevron(idx) => 0x4142_2000 + idx as u64,
        AddressBarHitKind::DropdownItem(idx) => 0x4142_3000 + idx as u64,
        AddressBarHitKind::BreadcrumbDropdownSearchBox => 0x4142_000C,
        AddressBarHitKind::BreadcrumbDropdownItem(idx) => 0x4142_4000 + idx as u64,
        AddressBarHitKind::DropdownHistoryDelete(idx) => 0x4142_5000 + idx as u64,
    };
    node ^ salt
}

#[must_use]
pub const fn resolve_address_bar_segment_hit(
    root_node: u64,
    hit_node: u64,
    segment_count: usize,
) -> Option<usize> {
    let salt = hit_node ^ root_node;
    if salt >= 0x4142_1000 && salt < 0x4142_1000 + segment_count as u64 {
        return Some((salt - 0x4142_1000) as usize);
    }
    None
}

#[must_use]
pub const fn resolve_address_bar_sub_node(
    root_node: u64,
    hit_node: u64,
    segment_count: usize,
    dropdown_count: usize,
    breadcrumb_dropdown_count: usize,
) -> Option<AddressBarHitKind> {
    let salt = hit_node ^ root_node;
    match salt {
        0x4142_0001 => Some(AddressBarHitKind::NavBack),
        0x4142_0002 => Some(AddressBarHitKind::NavForward),
        0x4142_0003 => Some(AddressBarHitKind::NavUp),
        0x4142_0004 => Some(AddressBarHitKind::Refresh),
        0x4142_0009 => Some(AddressBarHitKind::RootChevron),
        0x4142_0005 => Some(AddressBarHitKind::OverflowButton),
        0x4142_0006 => Some(AddressBarHitKind::EditTrigger),
        0x4142_0007 => Some(AddressBarHitKind::SearchBox),
        0x4142_0008 => Some(AddressBarHitKind::SearchClear),
        0x4142_000A => Some(AddressBarHitKind::EditClear),
        0x4142_000B => Some(AddressBarHitKind::HistoryDropdownButton),
        0x4142_000C => Some(AddressBarHitKind::BreadcrumbDropdownSearchBox),
        _ if salt >= 0x4142_1000 && salt < 0x4142_1000 + segment_count as u64 => {
            Some(AddressBarHitKind::Segment((salt - 0x4142_1000) as usize))
        }
        _ if salt >= 0x4142_2000 && salt < 0x4142_2000 + segment_count as u64 => Some(
            AddressBarHitKind::SegmentChevron((salt - 0x4142_2000) as usize),
        ),
        _ if salt >= 0x4142_3000 && salt < 0x4142_3000 + dropdown_count as u64 => Some(
            AddressBarHitKind::DropdownItem((salt - 0x4142_3000) as usize),
        ),
        _ if salt >= 0x4142_4000 && salt < 0x4142_4000 + breadcrumb_dropdown_count as u64 => Some(
            AddressBarHitKind::BreadcrumbDropdownItem((salt - 0x4142_4000) as usize),
        ),
        _ if salt >= 0x4142_5000 && salt < 0x4142_5000 + dropdown_count as u64 => Some(
            AddressBarHitKind::DropdownHistoryDelete((salt - 0x4142_5000) as usize),
        ),
        _ => None,
    }
}

#[must_use]
pub const fn address_bar_dropdown_overlay_key(root_node: u64) -> u64 {
    root_node ^ 0x4142_4F56_0001
}

#[must_use]
pub const fn address_bar_breadcrumb_dropdown_overlay_key(root_node: u64) -> u64 {
    root_node ^ 0x4142_4F56_0002
}

pub fn address_bar_owns_node(
    root_node: u64,
    candidate_node: u64,
    desc: &AddressBarDesc,
    state: &AddressBarState,
) -> bool {
    if candidate_node == root_node {
        return true;
    }
    for kind in [
        AddressBarHitKind::NavBack,
        AddressBarHitKind::NavForward,
        AddressBarHitKind::NavUp,
        AddressBarHitKind::Refresh,
        AddressBarHitKind::RootChevron,
        AddressBarHitKind::OverflowButton,
        AddressBarHitKind::EditTrigger,
        AddressBarHitKind::EditClear,
        AddressBarHitKind::HistoryDropdownButton,
        AddressBarHitKind::SearchBox,
        AddressBarHitKind::SearchClear,
    ] {
        if candidate_node == address_bar_sub_node(root_node, kind) {
            return true;
        }
    }
    for idx in 0..desc.segments.len() {
        if candidate_node == address_bar_sub_node(root_node, AddressBarHitKind::Segment(idx))
            || candidate_node
                == address_bar_sub_node(root_node, AddressBarHitKind::SegmentChevron(idx))
        {
            return true;
        }
    }
    if state.dropdown_open {
        if candidate_node == address_bar_dropdown_overlay_key(root_node) {
            return true;
        }
        let count = state.active_dropdown_info(desc).map_or(0, |(_, len)| len);
        for idx in 0..count {
            if candidate_node
                == address_bar_sub_node(root_node, AddressBarHitKind::DropdownItem(idx))
                || candidate_node
                    == address_bar_sub_node(
                        root_node,
                        AddressBarHitKind::DropdownHistoryDelete(idx),
                    )
            {
                return true;
            }
        }
    }
    if state.breadcrumb_dropdown_anchor.is_some() {
        let bdd_overlay_key = address_bar_breadcrumb_dropdown_overlay_key(root_node);
        if candidate_node == bdd_overlay_key
            || candidate_node
                == address_bar_sub_node(root_node, AddressBarHitKind::BreadcrumbDropdownSearchBox)
            || candidate_node == input_dropdown_keyboard_node(bdd_overlay_key)
            || candidate_node == input_dropdown_shortcut_popover_key(bdd_overlay_key)
        {
            return true;
        }
        for idx in 0..desc.breadcrumb_dropdown_items.len() {
            if candidate_node
                == address_bar_sub_node(root_node, AddressBarHitKind::BreadcrumbDropdownItem(idx))
            {
                return true;
            }
        }
    }
    false
}

fn dropdown_history_delete_rect(row_rect: Rect) -> Rect {
    let size = 20.0f32.min(row_rect.height().max(0.0));
    Rect::new(
        (row_rect.max().x - size - 4.0).max(row_rect.origin.x),
        row_rect.origin.y + (row_rect.height() - size) * 0.5,
        size,
        size,
    )
}

#[must_use]
pub fn build_dropdown_row_rich_text(
    rect: Rect,
    resolved: &ResolvedSearchItem,
    font_size: f32,
    z: u16,
) -> RichTextLineDesc {
    build_search_row_rich_text(rect, resolved, font_size, z)
}

#[must_use]
pub fn build_breadcrumb_dropdown_row_rich_text(
    rect: Rect,
    resolved: &ResolvedBreadcrumbDropdownItem,
    font_size: f32,
    z: u16,
) -> RichTextLineDesc {
    let base_style = TextStyle::sized(font_size);
    let spans: Vec<TextSpan> = build_highlight_spans(
        &resolved.item.label,
        &resolved.label_char_ranges,
        base_style.clone(),
        Token::TEXT_PRIMARY,
        Token::PRIMARY,
        Some(Token::PRIMARY_SOFT),
    );
    RichTextLineDesc::new(rect, resolved.item.label.clone(), spans)
        .with_base_style(base_style)
        .with_z(z)
}

fn rect_to_i32(r: Rect) -> [i32; 4] {
    [
        r.origin.x.round() as i32,
        r.origin.y.round() as i32,
        r.size.x.round() as i32,
        r.size.y.round() as i32,
    ]
}

fn compute_footer_keyboard_rect(footer_rect: Rect) -> Rect {
    let btn = INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE;
    Rect::new(
        (footer_rect.max().x - btn - 6.0).max(footer_rect.origin.x + 4.0),
        footer_rect.origin.y + (footer_rect.height() - btn) * 0.5,
        btn,
        btn,
    )
}

fn close_hover_popover_if_open(
    popover: &mut NestedHoverPopoverState,
    keyboard_rect: &mut Rect,
) -> bool {
    if popover.open {
        popover.close();
        *keyboard_rect = Rect::ZERO;
        true
    } else {
        false
    }
}

fn trailing_whitespace_advance(trailing_ws: &str, font_size: f32) -> f32 {
    let space_w = (font_size * 0.32).max(4.0);
    trailing_ws
        .chars()
        .map(|ch| {
            if ch == '\t' {
                space_w * 4.0
            } else if ch.is_ascii() {
                space_w
            } else {
                font_size
            }
        })
        .sum()
}

fn measure_text_advance_with_shaper<F>(shape: &mut F, text: &str, font_size: f32) -> f32
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    if text.is_empty() {
        return 0.0;
    }
    let trimmed_end = text.trim_end_matches(char::is_whitespace);
    let trailing_w =
        trailing_whitespace_advance(text.get(trimmed_end.len()..).unwrap_or(""), font_size);
    if trimmed_end.is_empty() {
        return trailing_w;
    }
    let glyphs = shape(trimmed_end, Vec2::ZERO, font_size);
    let base_w = if glyphs.is_empty() {
        estimate_address_bar_text_width(trimmed_end, font_size)
    } else {
        glyphs.iter().map(|g| g.rect.max().x).fold(0.0f32, f32::max)
    };
    base_w + trailing_w
}

fn estimate_address_bar_text_width(text: &str, font_size: f32) -> f32 {
    let narrow = (font_size * 0.56).max(6.0);
    let wide = (font_size * 0.96).max(narrow);
    text.chars()
        .map(|ch| if ch.is_ascii() { narrow } else { wide })
        .sum()
}

fn byte_offset_for_x<F>(text: &str, local_x: f32, mut measure_width: F) -> usize
where
    F: FnMut(&str) -> f32,
{
    if local_x <= 0.0 || text.is_empty() {
        return 0;
    }
    let mut prev_w = 0.0f32;
    for (start, ch) in text.char_indices() {
        let end = start + ch.len_utf8();
        let next_w = measure_width(text.get(..end).unwrap_or(""));
        let mid = (prev_w + next_w) * 0.5;
        if local_x < mid {
            return start;
        }
        prev_w = next_w;
    }
    text.len()
}

fn chord_to_text_event(chord: KeyChord) -> Option<TextInputEvent> {
    if chord.ctrl && !chord.alt && !chord.meta {
        return match chord.key {
            KeyName::Named("ArrowLeft") => Some(TextInputEvent::MoveWordLeft {
                extend: chord.shift,
            }),
            KeyName::Named("ArrowRight") => Some(TextInputEvent::MoveWordRight {
                extend: chord.shift,
            }),
            KeyName::Named("Backspace") => Some(TextInputEvent::DeleteWordBack),
            KeyName::Named("Delete") => Some(TextInputEvent::DeleteWordForward),
            _ => None,
        };
    }
    if chord.alt || chord.meta {
        return None;
    }
    match chord.key {
        KeyName::Named("Backspace") => Some(TextInputEvent::Backspace),
        KeyName::Named("Delete") => Some(TextInputEvent::Delete),
        KeyName::Named("ArrowLeft") => Some(TextInputEvent::MoveLeft {
            extend: chord.shift,
        }),
        KeyName::Named("ArrowRight") => Some(TextInputEvent::MoveRight {
            extend: chord.shift,
        }),
        KeyName::Named("Home") => Some(TextInputEvent::Home {
            extend: chord.shift,
        }),
        KeyName::Named("End") => Some(TextInputEvent::End {
            extend: chord.shift,
        }),
        KeyName::Char(ch) if !ch.is_control() => Some(TextInputEvent::Insert(ch.to_string())),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AddressBarTextVisual {
    pub edit_visual: TextInputVisual,
    pub search_visual: TextInputVisual,
}

impl Default for AddressBarTextVisual {
    fn default() -> Self {
        let hidden = TextInputVisual {
            caret: Rect::ZERO,
            selection: None,
            preedit: None,
            caret_visible: false,
        };
        Self {
            edit_visual: hidden,
            search_visual: hidden,
        }
    }
}

#[must_use]
pub fn compute_text_edit_visual<F>(
    edit: &TextEditState,
    text_rect: Rect,
    active: bool,
    measure_width: F,
) -> TextInputVisual
where
    F: FnMut(&str) -> f32,
{
    compute_text_edit_visual_with_blink(edit, text_rect, active, true, measure_width)
}

#[must_use]
pub fn compute_text_edit_visual_with_blink<F>(
    edit: &TextEditState,
    text_rect: Rect,
    active: bool,
    caret_blink_visible: bool,
    mut measure_width: F,
) -> TextInputVisual
where
    F: FnMut(&str) -> f32,
{
    let text = edit.text();
    let scroll_x = edit.scroll_x();
    let x_at = |byte_offset: usize, measure: &mut F| -> f32 {
        let clamped = floor_boundary(text, byte_offset.min(text.len()));
        let prefix_w = if clamped == 0 {
            0.0
        } else {
            measure(text.get(..clamped).unwrap_or(""))
        };
        (text_rect.origin.x + prefix_w - scroll_x).clamp(text_rect.origin.x, text_rect.max().x)
    };

    let caret_x = x_at(edit.cursor(), &mut measure_width);
    let rect_h = text_rect.size.y.max(0.0);
    let caret_h = (rect_h - 12.0).max(12.0).min(rect_h);
    let caret_y = text_rect.origin.y + (rect_h - caret_h) * 0.5;
    let caret = Rect::new(caret_x, caret_y, 1.5, caret_h);

    let selection = edit.selection().and_then(|(start, end)| {
        let x0 = x_at(start, &mut measure_width);
        let x1 = x_at(end, &mut measure_width);
        let w = (x1 - x0).max(0.0);
        (w > 0.5).then_some(Rect::new(x0, caret_y, w, caret_h))
    });

    let preedit = edit.preedit().and_then(|(start, end)| {
        let x0 = x_at(start, &mut measure_width);
        let x1 = x_at(end, &mut measure_width);
        let w = (x1 - x0).max(0.0);
        (w > 0.5).then_some(Rect::new(x0, caret_y + caret_h, w, 1.5))
    });

    TextInputVisual {
        caret,
        selection,
        preedit,
        caret_visible: active
            && edit.selection().is_none()
            && (edit.preedit().is_some() || caret_blink_visible),
    }
}

fn push_selection_overlay(
    visual: &TextInputVisual,
    active: bool,
    disabled: bool,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
) {
    let mut selection = surface(
        visual.selection.unwrap_or(Rect::ZERO),
        2.0,
        Token::SELECTION,
        z,
    );
    selection.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        Default::default(),
        SubElement::Background as u16,
    );
    selection.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z,
        if active && !disabled && visual.selection.is_some() {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(selection);
}

fn push_caret_and_preedit_overlays(
    visual: &TextInputVisual,
    active: bool,
    has_preedit: bool,
    disabled: bool,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
) {
    let mut caret = surface(visual.caret, 0.0, Token::TEXT_PRIMARY, z);
    caret.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        Default::default(),
        SubElement::Content as u16,
    );
    caret.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z,
        if active && !disabled && visual.caret_visible {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(caret);

    let mut preedit = surface(
        visual.preedit.unwrap_or(Rect::ZERO),
        0.0,
        Token::PREEDIT_UNDERLINE,
        z,
    );
    preedit.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        Default::default(),
        SubElement::Content as u16,
    );
    preedit.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z,
        if active && !disabled && has_preedit && visual.preedit.is_some() {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(preedit);
}

#[must_use]
pub fn emit_address_bar_text_layer(
    primary_glyphs: &[GlyphQuad],
    placeholder_glyphs: &[GlyphQuad],
    visual: &TextInputVisual,
    active: bool,
    has_preedit: bool,
    disabled: bool,
    z: u16,
) -> WidgetOutput {
    emit_address_bar_text_layer_with_runs(
        &[(primary_glyphs, 1.0)],
        placeholder_glyphs,
        visual,
        active,
        has_preedit,
        disabled,
        z,
    )
}

#[must_use]
pub fn emit_address_bar_text_layer_with_runs(
    primary_runs: &[(&[GlyphQuad], f32)],
    placeholder_glyphs: &[GlyphQuad],
    visual: &TextInputVisual,
    active: bool,
    has_preedit: bool,
    disabled: bool,
    z: u16,
) -> WidgetOutput {
    let primary_count: usize = primary_runs.iter().map(|(quads, _)| quads.len()).sum();
    let mut primitives = Vec::with_capacity(3 + primary_count + placeholder_glyphs.len());
    let mut payloads = Vec::with_capacity(primary_count + placeholder_glyphs.len());
    let text_z = z.saturating_add(2);

    push_selection_overlay(visual, active, disabled, text_z, &mut primitives);
    let primary_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    for &(quads, opacity) in primary_runs {
        if !quads.is_empty() {
            glyphs_with_opacity(
                quads,
                primary_color,
                opacity,
                text_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }
    emit_glyphs(
        placeholder_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_SECONDARY
        },
        text_z,
        &mut primitives,
        &mut payloads,
    );
    push_caret_and_preedit_overlays(
        visual,
        active,
        has_preedit,
        disabled,
        text_z,
        &mut primitives,
    );

    WidgetOutput {
        primitives,
        payloads,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_address_bar_dropdown_text_overlay(
    overlay_key: u64,
    popup_rect: Rect,
    dropdown_glyphs: &[GlyphQuad],
    disabled: bool,
) -> WidgetOutput {
    if dropdown_glyphs.is_empty() {
        return WidgetOutput::default();
    }
    emit_address_bar_dropdown_text_overlay_runs(
        overlay_key,
        popup_rect,
        &[(dropdown_glyphs, 1.0)],
        disabled,
    )
}

#[must_use]
pub fn emit_address_bar_dropdown_text_overlay_runs(
    overlay_key: u64,
    popup_rect: Rect,
    runs: &[(&[GlyphQuad], f32)],
    disabled: bool,
) -> WidgetOutput {
    emit_address_bar_dropdown_text_overlay_runs_with_placement(
        overlay_key,
        popup_rect,
        crate::overlay::Placement::BottomStart,
        runs,
        disabled,
    )
}

#[must_use]
pub fn emit_address_bar_dropdown_text_overlay_runs_with_placement(
    overlay_key: u64,
    popup_rect: Rect,
    placement: crate::overlay::Placement,
    runs: &[(&[GlyphQuad], f32)],
    disabled: bool,
) -> WidgetOutput {
    let total_glyphs: usize = runs.iter().map(|(quads, _)| quads.len()).sum();
    if total_glyphs == 0 {
        return WidgetOutput::default();
    }
    let mut overlay = crate::OverlaySurface::menu(overlay_key, popup_rect)
        .with_motion(crate::overlay::OverlayMotionKind::PopupSlide)
        .with_placement(placement);
    let color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    for &(quads, opacity) in runs {
        if !quads.is_empty() {
            glyphs_with_opacity(
                quads,
                color,
                opacity,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        }
    }
    let mut out = WidgetOutput::default();
    out.overlays.push(overlay);
    out
}

#[must_use]
pub fn emit_address_bar_dropdown_text_layer(
    dropdown_glyphs: &[GlyphQuad],
    disabled: bool,
    z: u16,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(dropdown_glyphs.len());
    let mut payloads = Vec::with_capacity(dropdown_glyphs.len());
    emit_glyphs(
        dropdown_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z.saturating_add(6),
        &mut primitives,
        &mut payloads,
    );
    WidgetOutput {
        primitives,
        payloads,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_address_bar(
    node: u64,
    desc: &AddressBarDesc,
    state: &AddressBarState,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_address_bar_with_visual(
        node,
        desc,
        state,
        control,
        glyphs,
        &[],
        &AddressBarTextVisual::default(),
    )
}

#[must_use]
pub fn emit_address_bar_chrome(
    node: u64,
    desc: &AddressBarDesc,
    state: &AddressBarState,
    control: ControlState,
) -> WidgetOutput {
    emit_address_bar_chrome_with_shaper(node, desc, state, control, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_address_bar_chrome_with_shaper<F>(
    node: u64,
    desc: &AddressBarDesc,
    state: &AddressBarState,
    control: ControlState,
    shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    emit_address_bar_inner(
        node,
        desc,
        state,
        control,
        &[],
        &[],
        &[],
        &AddressBarTextVisual::default(),
        false,
        shape,
    )
}

#[must_use]
pub fn emit_address_bar_with_visual(
    node: u64,
    desc: &AddressBarDesc,
    state: &AddressBarState,
    control: ControlState,
    primary_glyphs: &[GlyphQuad],
    placeholder_glyphs: &[GlyphQuad],
    visual: &AddressBarTextVisual,
) -> WidgetOutput {
    emit_address_bar_with_dropdown(
        node,
        desc,
        state,
        control,
        primary_glyphs,
        placeholder_glyphs,
        &[],
        visual,
    )
}

#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn emit_address_bar_with_dropdown(
    node: u64,
    desc: &AddressBarDesc,
    state: &AddressBarState,
    control: ControlState,
    primary_glyphs: &[GlyphQuad],
    placeholder_glyphs: &[GlyphQuad],
    dropdown_glyphs: &[GlyphQuad],
    visual: &AddressBarTextVisual,
) -> WidgetOutput {
    emit_address_bar_with_dropdown_and_shaper(
        node,
        desc,
        state,
        control,
        primary_glyphs,
        placeholder_glyphs,
        dropdown_glyphs,
        visual,
        |_, _, _| Vec::new(),
    )
}

#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn emit_address_bar_with_dropdown_and_shaper<F>(
    node: u64,
    desc: &AddressBarDesc,
    state: &AddressBarState,
    control: ControlState,
    primary_glyphs: &[GlyphQuad],
    placeholder_glyphs: &[GlyphQuad],
    dropdown_glyphs: &[GlyphQuad],
    visual: &AddressBarTextVisual,
    shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    emit_address_bar_inner(
        node,
        desc,
        state,
        control,
        primary_glyphs,
        placeholder_glyphs,
        dropdown_glyphs,
        visual,
        true,
        shape,
    )
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn emit_address_bar_inner<F>(
    node: u64,
    desc: &AddressBarDesc,
    state: &AddressBarState,
    control: ControlState,
    primary_glyphs: &[GlyphQuad],
    placeholder_glyphs: &[GlyphQuad],
    dropdown_glyphs: &[GlyphQuad],
    visual: &AddressBarTextVisual,
    emit_text_overlays: bool,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let layout = compute_layout(desc);
    let z = desc.z;
    let total_glyphs = primary_glyphs.len() + placeholder_glyphs.len() + dropdown_glyphs.len();
    let mut primitives = Vec::with_capacity(24 + layout.segments.len() * 2 + total_glyphs);
    let mut payloads = Vec::with_capacity(total_glyphs);
    let mut icons = Vec::with_capacity(10 + layout.segments.len());

    let nav_slots: [(Option<Rect>, AddressBarHitKind, bool); 4] = [
        (
            layout.back_rect,
            AddressBarHitKind::NavBack,
            desc.can_go_back,
        ),
        (
            layout.forward_rect,
            AddressBarHitKind::NavForward,
            desc.can_go_forward,
        ),
        (layout.up_rect, AddressBarHitKind::NavUp, desc.can_go_up),
        (layout.refresh_rect, AddressBarHitKind::Refresh, true),
    ];
    for (slot_rect, kind, enabled) in nav_slots {
        let Some(btn_r) = slot_rect else {
            continue;
        };
        let active = !control.disabled && enabled;
        let is_pressed = active
            && (state.pressed_hit == Some(kind)
                || (state.hovered_hit == Some(kind) && control.phase == PointerPhase::Pressed));
        let is_hovered = active && state.hovered_hit == Some(kind);
        let fill = if is_pressed {
            Token::PRESSED
        } else if is_hovered {
            Token::HOVER
        } else {
            Token::NONE
        };
        let icon_color = if active {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_DISABLED
        };
        primitives.push(surface(btn_r, INNER_RADIUS, fill, z + 1));
        let nav_icon = match kind {
            AddressBarHitKind::NavBack => Some(FluentIcon::ArrowLeft),
            AddressBarHitKind::NavForward => Some(FluentIcon::ArrowRight),
            AddressBarHitKind::NavUp => Some(FluentIcon::ArrowUp),
            AddressBarHitKind::Refresh => Some(FluentIcon::Refresh),
            _ => None,
        };
        if let Some(icon) = nav_icon {
            let nav_slot = match kind {
                AddressBarHitKind::NavBack => 1,
                AddressBarHitKind::NavForward => 2,
                AddressBarHitKind::NavUp => 3,
                _ => 4,
            };
            let nav_src = IconSource::fluent(icon);
            icons.push(
                IconDrawCommand::centered(
                    nav_src.clone(),
                    btn_r,
                    16.0,
                    IconRenderOptions::new(icon_color)
                        .with_disabled(!active)
                        .with_z(z + 2),
                )
                .with_motion_slot(icon_motion_action(
                    nav_slot,
                    &nav_src,
                    Some(address_bar_sub_node(node, kind)),
                    EnterDelayToken::Micro,
                    !active,
                    false,
                    IconMotionOverride::Default,
                )),
            );
        }
    }

    let addr_r = layout.address_rect;
    let is_borderless_pill = desc.chrome_style == AddressBarChromeStyle::BorderlessPill;
    let bar_radius = if is_borderless_pill {
        PILL_BAR_RADIUS
    } else {
        BAR_RADIUS
    };
    let addr_sub_active = matches!(
        state.hovered_hit,
        Some(
            AddressBarHitKind::RootChevron
                | AddressBarHitKind::OverflowButton
                | AddressBarHitKind::Segment(_)
                | AddressBarHitKind::SegmentChevron(_)
                | AddressBarHitKind::EditTrigger
                | AddressBarHitKind::EditClear
                | AddressBarHitKind::HistoryDropdownButton
        )
    ) || matches!(
        state.pressed_hit,
        Some(
            AddressBarHitKind::RootChevron
                | AddressBarHitKind::OverflowButton
                | AddressBarHitKind::Segment(_)
                | AddressBarHitKind::SegmentChevron(_)
                | AddressBarHitKind::EditTrigger
                | AddressBarHitKind::EditClear
                | AddressBarHitKind::HistoryDropdownButton
        )
    );
    let bg = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else if is_borderless_pill {
        if control.phase == PointerPhase::Hovered || addr_sub_active || state.editing {
            Token::CONTROL_HOVER
        } else {
            Token::PILL_INPUT_FILL
        }
    } else {
        Token::CONTROL_FILL
    };
    let (border, border_width) = if is_borderless_pill {
        (Token::NONE, 0.0)
    } else if control.disabled {
        (Token::CONTROL_DISABLED_BORDER, 1.0)
    } else if control.phase == PointerPhase::Hovered || addr_sub_active || state.editing {
        (Token::OUTLINE_STRONG, 1.0)
    } else {
        (Token::CONTROL_STROKE, 1.0)
    };
    primitives.push(outlined(
        addr_r,
        bar_radius,
        bg,
        border,
        border_width,
        0.0,
        z,
    ));

    primitives.push(focus_underline(
        addr_r,
        bar_radius,
        z,
        if !control.disabled && (state.editing || (control.focused && !state.search_focused)) {
            1.0
        } else {
            0.0
        },
    ));

    let root_icon = desc.root_icon();
    let root_icon_color = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    if layout.root_icon_rect.width() > 0.0 && layout.root_icon_rect.height() > 0.0 {
        push_widget_icon_command(
            &root_icon,
            layout.root_icon_rect,
            ROOT_ICON_SIZE,
            root_icon_color,
            control.disabled,
            z + 1,
            &mut icons,
        );
        if let Some(first_badge) = desc.segments.first().and_then(|seg| seg.icon_badge) {
            push_icon_badge_command(
                Some(first_badge),
                layout.root_icon_rect,
                root_icon_color,
                control.disabled,
                z + 1,
                &mut icons,
            );
        }
    }

    if let Some(rc_r) = layout.root_chevron_rect {
        let rc_open = !state.editing
            && state.breadcrumb_dropdown_anchor == Some(BreadcrumbDropdownAnchor::Root);
        let rc_fill = if state.editing || control.disabled {
            Token::NONE
        } else if rc_open
            || state.pressed_hit == Some(AddressBarHitKind::RootChevron)
            || (state.hovered_hit == Some(AddressBarHitKind::RootChevron)
                && control.phase == PointerPhase::Pressed)
        {
            Token::PRESSED
        } else if state.hovered_hit == Some(AddressBarHitKind::RootChevron) {
            Token::HOVER
        } else {
            Token::NONE
        };
        let rc_color = if state.editing {
            Token::NONE
        } else if control.disabled {
            Token::TEXT_DISABLED
        } else if rc_open {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        primitives.push(surface(rc_r, INNER_RADIUS, rc_fill, z + 1));
        icons.push(
            IconDrawCommand::centered(
                IconSource::fluent(if rc_open {
                    FluentIcon::ChevronDown
                } else {
                    FluentIcon::ChevronRight
                }),
                rc_r,
                12.0,
                IconRenderOptions::new(rc_color)
                    .with_opacity(if state.editing { 0.0 } else { 1.0 })
                    .with_disabled(control.disabled)
                    .with_z(z + 2),
            )
            .with_motion_slot(icon_motion_state_morph(
                10,
                Some(address_bar_sub_node(node, AddressBarHitKind::RootChevron)),
                if rc_open { 1.0 } else { 0.0 },
                control.disabled || state.editing,
                IconMotionOverride::Default,
            )),
        );
    }

    if let Some(ov_r) = layout.overflow_rect {
        let ov_fill = if state.editing || control.disabled {
            Token::NONE
        } else if state.pressed_hit == Some(AddressBarHitKind::OverflowButton)
            || (state.hovered_hit == Some(AddressBarHitKind::OverflowButton)
                && control.phase == PointerPhase::Pressed)
        {
            Token::PRESSED
        } else if state.hovered_hit == Some(AddressBarHitKind::OverflowButton) {
            Token::HOVER
        } else {
            Token::NONE
        };
        let ov_color = if state.editing {
            Token::NONE
        } else if control.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_SECONDARY
        };
        primitives.push(surface(ov_r, INNER_RADIUS, ov_fill, z + 1));
        let ov_src = IconSource::fluent(FluentIcon::ChevronsLeft);
        icons.push(
            IconDrawCommand::centered(
                ov_src.clone(),
                ov_r,
                12.0,
                IconRenderOptions::new(ov_color)
                    .with_opacity(if state.editing { 0.0 } else { 1.0 })
                    .with_disabled(control.disabled)
                    .with_z(z + 2),
            )
            .with_motion_slot(icon_motion_action(
                11,
                &ov_src,
                Some(address_bar_sub_node(
                    node,
                    AddressBarHitKind::OverflowButton,
                )),
                EnterDelayToken::Micro,
                control.disabled || state.editing,
                false,
                IconMotionOverride::Default,
            )),
        );
    }

    for seg in &layout.segments {
        let seg_kind = AddressBarHitKind::Segment(seg.index);
        let seg_desc = desc.segments.get(seg.index);
        let seg_fill = if state.editing || control.disabled {
            Token::NONE
        } else if state.pressed_hit == Some(seg_kind)
            || (state.hovered_hit == Some(seg_kind) && control.phase == PointerPhase::Pressed)
        {
            Token::PRESSED
        } else if state.hovered_hit == Some(seg_kind) {
            Token::HOVER
        } else {
            Token::NONE
        };
        let seg_border = if state.editing || control.disabled {
            None
        } else {
            seg_desc.and_then(|segment| segment.border_highlight)
        };
        if let Some(highlight) = seg_border {
            primitives.push(outlined(
                seg.label_rect,
                INNER_RADIUS,
                seg_fill,
                highlight,
                1.5,
                0.0,
                z + 1,
            ));
        } else {
            primitives.push(surface(seg.label_rect, INNER_RADIUS, seg_fill, z + 1));
        }
        if !state.editing && !control.disabled {
            if let Some(tint_token) = seg_desc.and_then(|segment| segment.tint_fill) {
                let mut tint = surface(seg.label_rect, INNER_RADIUS, tint_token, z + 1);
                tint.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, 0.10);
                primitives.push(tint);
            }
            if seg.index > 0 {
                if let Some(seg_badge) = seg_desc.and_then(|segment| segment.icon_badge) {
                    let badge_anchor = Rect::new(
                        seg.label_rect.origin.x + 2.0,
                        seg.label_rect.origin.y
                            + (seg.label_rect.height() - ROOT_ICON_SIZE).max(0.0) * 0.5,
                        ROOT_ICON_SIZE.min(seg.label_rect.width().max(0.0)),
                        ROOT_ICON_SIZE.min(seg.label_rect.height().max(0.0)),
                    );
                    push_icon_badge_command(
                        Some(seg_badge),
                        badge_anchor,
                        Token::TEXT_SECONDARY,
                        control.disabled,
                        z + 1,
                        &mut icons,
                    );
                }
            }
        }

        if let (Some(ti_r), Some((ti_icon, ti_color))) = (
            seg.trailing_icon_rect,
            desc.segments
                .get(seg.index)
                .and_then(|segment| segment.trailing_icon),
        ) {
            let icon_color = if state.editing {
                Token::NONE
            } else if control.disabled {
                Token::TEXT_DISABLED
            } else {
                ti_color.unwrap_or(Token::TEXT_SECONDARY)
            };
            icons.push(IconDrawCommand::centered(
                IconSource::fluent(ti_icon),
                ti_r,
                SEGMENT_TRAILING_ICON_SIZE,
                IconRenderOptions::new(icon_color)
                    .with_opacity(if state.editing { 0.0 } else { 1.0 })
                    .with_disabled(control.disabled)
                    .with_z(z + 2),
            ));
        }

        if let Some(chev_r) = seg.chevron_rect {
            let chev_kind = AddressBarHitKind::SegmentChevron(seg.index);
            let chev_open = !state.editing
                && state.breadcrumb_dropdown_anchor
                    == Some(BreadcrumbDropdownAnchor::Segment(seg.index));
            let chev_fill = if state.editing || control.disabled {
                Token::NONE
            } else if chev_open
                || state.pressed_hit == Some(chev_kind)
                || (state.hovered_hit == Some(chev_kind) && control.phase == PointerPhase::Pressed)
            {
                Token::PRESSED
            } else if state.hovered_hit == Some(chev_kind) {
                Token::HOVER
            } else {
                Token::NONE
            };
            let chev_color = if state.editing {
                Token::NONE
            } else if control.disabled {
                Token::TEXT_DISABLED
            } else if chev_open {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            primitives.push(surface(chev_r, INNER_RADIUS, chev_fill, z + 1));
            icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(if chev_open {
                        FluentIcon::ChevronDown
                    } else {
                        FluentIcon::ChevronRight
                    }),
                    chev_r,
                    12.0,
                    IconRenderOptions::new(chev_color)
                        .with_opacity(if state.editing { 0.0 } else { 1.0 })
                        .with_disabled(control.disabled)
                        .with_z(z + 2),
                )
                .with_motion_slot(icon_motion_state_morph(
                    100_u16.saturating_add(seg.index as u16),
                    Some(address_bar_sub_node(node, chev_kind)),
                    if chev_open { 1.0 } else { 0.0 },
                    control.disabled || state.editing,
                    IconMotionOverride::Default,
                )),
            );
        }
    }

    if let Some(clear_r) = layout.edit_clear_rect {
        let show_edit_clear =
            !control.disabled && state.editing && !state.current_edit_text().is_empty();
        let clear_fill = if !show_edit_clear {
            Token::NONE
        } else if state.pressed_hit == Some(AddressBarHitKind::EditClear)
            || (state.hovered_hit == Some(AddressBarHitKind::EditClear)
                && control.phase == PointerPhase::Pressed)
        {
            Token::PRESSED
        } else if state.hovered_hit == Some(AddressBarHitKind::EditClear) {
            Token::HOVER
        } else {
            Token::NONE
        };
        let clear_color = if show_edit_clear {
            Token::TEXT_SECONDARY
        } else {
            Token::NONE
        };
        primitives.push(surface(clear_r, INNER_RADIUS, clear_fill, z + 1));
        let edit_clear_src = IconSource::fluent(FluentIcon::Close);
        icons.push(
            IconDrawCommand::centered(
                edit_clear_src.clone(),
                clear_r,
                12.0,
                IconRenderOptions::new(clear_color)
                    .with_opacity(if show_edit_clear { 1.0 } else { 0.0 })
                    .with_disabled(!show_edit_clear)
                    .with_z(z + 2),
            )
            .with_motion_slot(icon_motion_action(
                12,
                &edit_clear_src,
                Some(address_bar_sub_node(node, AddressBarHitKind::EditClear)),
                EnterDelayToken::Micro,
                !show_edit_clear,
                false,
                IconMotionOverride::Default,
            )),
        );
    }

    if let Some(hd_r) = layout.history_dropdown_rect {
        let active = !control.disabled;
        let hd_fill = if !active {
            Token::NONE
        } else if state.pressed_hit == Some(AddressBarHitKind::HistoryDropdownButton)
            || (state.hovered_hit == Some(AddressBarHitKind::HistoryDropdownButton)
                && control.phase == PointerPhase::Pressed)
        {
            Token::PRESSED
        } else if state.hovered_hit == Some(AddressBarHitKind::HistoryDropdownButton)
            || state.dropdown_open
        {
            Token::HOVER
        } else {
            Token::NONE
        };
        let hd_color = if active {
            Token::TEXT_SECONDARY
        } else {
            Token::TEXT_DISABLED
        };
        primitives.push(surface(hd_r, INNER_RADIUS, hd_fill, z + 1));
        icons.push(
            IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::ChevronDown),
                hd_r,
                12.0,
                IconRenderOptions::new(hd_color)
                    .with_disabled(!active)
                    .with_z(z + 2),
            )
            .with_motion_slot(icon_motion_state_morph(
                13,
                Some(address_bar_sub_node(
                    node,
                    AddressBarHitKind::HistoryDropdownButton,
                )),
                if state.dropdown_open { 1.0 } else { 0.0 },
                !active,
                IconMotionOverride::Default,
            )),
        );
    }

    if let Some(sr) = layout.search_rect {
        let search_sub_active = matches!(
            state.hovered_hit,
            Some(AddressBarHitKind::SearchBox | AddressBarHitKind::SearchClear)
        ) || matches!(
            state.pressed_hit,
            Some(AddressBarHitKind::SearchBox | AddressBarHitKind::SearchClear)
        );
        let search_bg = if control.disabled {
            Token::CONTROL_DISABLED_BG
        } else if is_borderless_pill {
            if control.phase == PointerPhase::Hovered || search_sub_active || state.search_focused {
                Token::CONTROL_HOVER
            } else {
                Token::PILL_INPUT_FILL
            }
        } else {
            Token::CONTROL_FILL
        };
        let (search_border, search_border_width) = if is_borderless_pill {
            (Token::NONE, 0.0)
        } else if control.disabled {
            (Token::CONTROL_DISABLED_BORDER, 1.0)
        } else if state.search_focused || search_sub_active {
            (Token::OUTLINE_STRONG, 1.0)
        } else {
            (Token::CONTROL_STROKE, 1.0)
        };
        primitives.push(outlined(
            sr,
            bar_radius,
            search_bg,
            search_border,
            search_border_width,
            0.0,
            z,
        ));
        primitives.push(focus_underline(
            sr,
            bar_radius,
            z,
            if !control.disabled && state.search_focused {
                1.0
            } else {
                0.0
            },
        ));
        if let Some(icon_r) = layout.search_icon_rect {
            icons.push(IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::Search),
                icon_r,
                16.0,
                IconRenderOptions::new(if control.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                })
                .with_disabled(control.disabled)
                .with_z(z + 2),
            ));
        }
        if let Some(clear_r) = layout.search_clear_rect {
            let show_clear = !control.disabled && !state.search_core.text().is_empty();
            let clear_fill = if !show_clear {
                Token::NONE
            } else if state.pressed_hit == Some(AddressBarHitKind::SearchClear)
                || (state.hovered_hit == Some(AddressBarHitKind::SearchClear)
                    && control.phase == PointerPhase::Pressed)
            {
                Token::PRESSED
            } else if state.hovered_hit == Some(AddressBarHitKind::SearchClear) {
                Token::HOVER
            } else {
                Token::NONE
            };
            let clear_color = if show_clear {
                Token::TEXT_SECONDARY
            } else {
                Token::NONE
            };
            primitives.push(surface(clear_r, INNER_RADIUS, clear_fill, z + 1));
            let search_clear_src = IconSource::fluent(FluentIcon::Close);
            icons.push(
                IconDrawCommand::centered(
                    search_clear_src.clone(),
                    clear_r,
                    12.0,
                    IconRenderOptions::new(clear_color)
                        .with_opacity(if show_clear { 1.0 } else { 0.0 })
                        .with_disabled(!show_clear)
                        .with_z(z + 2),
                )
                .with_motion_slot(icon_motion_action(
                    14,
                    &search_clear_src,
                    Some(address_bar_sub_node(node, AddressBarHitKind::SearchClear)),
                    EnterDelayToken::Micro,
                    !show_clear,
                    false,
                    IconMotionOverride::Default,
                )),
            );
        }
    }

    if emit_text_overlays {
        let edit_active = state.editing && !control.disabled;
        let search_active = layout.search_rect.is_some()
            && !layout.search_collapsed
            && state.search_focused
            && !control.disabled;

        push_selection_overlay(
            &visual.edit_visual,
            edit_active,
            control.disabled,
            z + 2,
            &mut primitives,
        );
        if layout.search_rect.is_some() {
            push_selection_overlay(
                &visual.search_visual,
                search_active,
                control.disabled,
                z + 2,
                &mut primitives,
            );
        }

        emit_glyphs(
            primary_glyphs,
            if control.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            },
            z + 2,
            &mut primitives,
            &mut payloads,
        );
        emit_glyphs(
            placeholder_glyphs,
            if control.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            },
            z + 2,
            &mut primitives,
            &mut payloads,
        );

        push_caret_and_preedit_overlays(
            &visual.edit_visual,
            edit_active,
            state.edit_core.preedit().is_some(),
            control.disabled,
            z + 2,
            &mut primitives,
        );
        if layout.search_rect.is_some() {
            push_caret_and_preedit_overlays(
                &visual.search_visual,
                search_active,
                state.search_core.preedit().is_some(),
                control.disabled,
                z + 2,
                &mut primitives,
            );
        }
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: (!control.disabled).then(|| {
            HitRegion::new(node, LAYER, u32::from(z), desc.rect).with_cursor(if state.editing {
                CursorKind::Text
            } else {
                CursorKind::Pointer
            })
        }),
        a11y: Some({
            let full_path = desc.full_path();
            let bar_label = if full_path.is_empty() {
                "Address bar".to_owned()
            } else {
                full_path.clone()
            };
            A11yNode::new(Role::Toolbar, bar_label, desc.rect)
                .with_value(full_path)
                .disabled(control.disabled)
        }),
        focusable: !control.disabled,
        ..Default::default()
    };

    out.begin_focus_scope(
        FocusScope::new(ScopeId::from_raw(node))
            .with_self_focusable(true)
            .with_enabled(!control.disabled)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::ADDRESS_BAR),
    );

    if !control.disabled {
        for (slot_rect, kind, enabled, label) in [
            (
                layout.back_rect,
                AddressBarHitKind::NavBack,
                desc.can_go_back,
                "Back",
            ),
            (
                layout.forward_rect,
                AddressBarHitKind::NavForward,
                desc.can_go_forward,
                "Forward",
            ),
            (
                layout.up_rect,
                AddressBarHitKind::NavUp,
                desc.can_go_up,
                "Up",
            ),
            (
                layout.refresh_rect,
                AddressBarHitKind::Refresh,
                true,
                "Refresh",
            ),
        ] {
            if let Some(btn_r) = slot_rect {
                let sub = address_bar_sub_node(node, kind);
                out.with_sub_control(
                    sub,
                    HitRegion::new(sub, LAYER, u32::from(z) + 1, btn_r).with_cursor(if enabled {
                        CursorKind::Pointer
                    } else {
                        CursorKind::Default
                    }),
                    A11yNode::new(Role::Button, label, btn_r)
                        .clickable()
                        .disabled(!enabled),
                    enabled,
                );
            }
        }

        if !state.editing {
            if let Some(rc_r) = layout.root_chevron_rect {
                let rc_sub = address_bar_sub_node(node, AddressBarHitKind::RootChevron);
                out.with_sub_control(
                    rc_sub,
                    HitRegion::new(rc_sub, LAYER, u32::from(z) + 2, rc_r)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::Button, "Root folders", rc_r).clickable(),
                    true,
                );
            }
            if let Some(ov_r) = layout.overflow_rect {
                let sub = address_bar_sub_node(node, AddressBarHitKind::OverflowButton);
                out.with_sub_control(
                    sub,
                    HitRegion::new(sub, LAYER, u32::from(z) + 2, ov_r)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::Button, "Overflow path segments", ov_r).clickable(),
                    true,
                );
            }
            for seg in &layout.segments {
                let seg_label = desc
                    .segments
                    .get(seg.index)
                    .map_or("", |s| s.label.as_str());
                let seg_sub = address_bar_sub_node(node, AddressBarHitKind::Segment(seg.index));
                out.with_sub_control(
                    seg_sub,
                    HitRegion::new(seg_sub, LAYER, u32::from(z) + 2, seg.label_rect)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(
                        Role::Button,
                        if seg_label.is_empty() {
                            "Folder"
                        } else {
                            seg_label
                        },
                        seg.label_rect,
                    )
                    .clickable(),
                    true,
                );
                if let Some(chev_r) = seg.chevron_rect {
                    let chev_sub =
                        address_bar_sub_node(node, AddressBarHitKind::SegmentChevron(seg.index));
                    out.with_sub_control(
                        chev_sub,
                        HitRegion::new(chev_sub, LAYER, u32::from(z) + 2, chev_r)
                            .with_cursor(CursorKind::Pointer),
                        A11yNode::new(Role::Button, "Subfolders", chev_r).clickable(),
                        true,
                    );
                }
            }
        }

        let edit_sub = address_bar_sub_node(node, AddressBarHitKind::EditTrigger);
        let edit_r = if state.editing {
            layout.address_rect
        } else {
            layout.edit_trigger_rect
        };
        let edit_value = if state.editing {
            state.current_edit_text().to_owned()
        } else {
            desc.full_path()
        };
        let mut edit_a11y = A11yNode::new(Role::TextInput, "Address", edit_r)
            .clickable()
            .with_value(edit_value);
        edit_a11y.actions.insert(A11yAction::SetValue);
        edit_a11y.actions.insert(A11yAction::ReplaceSelectedText);
        edit_a11y.actions.insert(A11yAction::SetTextSelection);
        out.with_sub_control(
            edit_sub,
            HitRegion::new(edit_sub, LAYER, u32::from(z) + 1, edit_r).with_cursor(CursorKind::Text),
            edit_a11y,
            false,
        );
        let edit_mode = if state.editing {
            TextInputMode::active_with_cursor_area(
                true,
                [
                    edit_r.origin.x,
                    edit_r.origin.y,
                    edit_r.size.x,
                    edit_r.size.y,
                ],
            )
        } else if state.search_focused {
            let sr = layout.search_rect.unwrap_or(desc.rect);
            TextInputMode::active_with_cursor_area(
                true,
                [sr.origin.x, sr.origin.y, sr.size.x, sr.size.y],
            )
        } else {
            TextInputMode::None
        };
        out.push_focus_node(
            FocusNode::new(FocusId::new(edit_sub))
                .with_text_input(edit_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        );

        if state.editing && !state.current_edit_text().is_empty() {
            if let Some(clear_r) = layout.edit_clear_rect {
                let clear_sub = address_bar_sub_node(node, AddressBarHitKind::EditClear);
                out.with_sub_control(
                    clear_sub,
                    HitRegion::new(clear_sub, LAYER, u32::from(z) + 2, clear_r)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::Button, "Clear address", clear_r).clickable(),
                    true,
                );
            }
        }

        if let Some(hd_r) = layout.history_dropdown_rect {
            let hd_sub = address_bar_sub_node(node, AddressBarHitKind::HistoryDropdownButton);
            out.with_sub_control(
                hd_sub,
                HitRegion::new(hd_sub, LAYER, u32::from(z) + 2, hd_r)
                    .with_cursor(CursorKind::Pointer),
                {
                    let mut hd_a11y = A11yNode::new(Role::Button, "Address history", hd_r)
                        .clickable()
                        .expanded(state.dropdown_open);
                    hd_a11y.actions.insert(A11yAction::Expand);
                    hd_a11y.actions.insert(A11yAction::Collapse);
                    hd_a11y
                },
                true,
            );
        }

        if let Some(bdd) = layout.compute_breadcrumb_dropdown_layout_for_state(desc, state) {
            let overlay_key = address_bar_breadcrumb_dropdown_overlay_key(node);
            let mut overlay = crate::OverlaySurface::menu(overlay_key, bdd.popup_rect)
                .with_surface_chrome(
                    SurfaceChrome::overlay(bdd.popup_rect, 0)
                        .with_node(overlay_key)
                        .with_radius(ACRYLIC_OVERLAY_RADIUS)
                        .with_shadow(ACRYLIC_OVERLAY_SHADOW)
                        .with_override_opt(desc.surface_override),
                )
                .with_motion(crate::overlay::OverlayMotionKind::PopupSlide)
                .with_placement(bdd.chosen_placement);
            overlay.hits.push(
                HitRegion::new(overlay_key, LAYER, 0, bdd.popup_rect)
                    .with_cursor(CursorKind::Default),
            );
            let is_filtering = state.is_breadcrumb_dropdown_filtering();
            let resolved_items = if is_filtering {
                state.resolve_breadcrumb_dropdown_items(desc)
            } else {
                Vec::new()
            };

            if let Some(sb_r) = bdd.search_box_rect {
                overlay.primitives.push(outlined(
                    sb_r,
                    INNER_RADIUS,
                    Token::CONTROL_FILL,
                    Token::CONTROL_STROKE,
                    1.0,
                    0.0,
                    1,
                ));
                overlay
                    .primitives
                    .push(focus_underline(sb_r, INNER_RADIUS, 2, 1.0));
                let search_icon_r = Rect::new(
                    sb_r.origin.x + 8.0,
                    sb_r.origin.y + (sb_r.height() - 14.0) * 0.5,
                    14.0,
                    14.0,
                );
                overlay.icons.push(IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::Search),
                    search_icon_r,
                    14.0,
                    IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(2),
                ));
                let query_text = state.breadcrumb_dropdown_search_core.text();
                let search_text_rect = Rect::new(
                    sb_r.origin.x + 28.0,
                    sb_r.origin.y,
                    (sb_r.width() - 36.0).max(0.0),
                    sb_r.height().max(0.0),
                );
                let text_y = sb_r.origin.y + (sb_r.height() - ADDRESS_BAR_FONT_SIZE) * 0.5;
                let search_visual = compute_text_edit_visual(
                    &state.breadcrumb_dropdown_search_core,
                    search_text_rect,
                    !control.disabled,
                    |candidate| {
                        measure_text_advance_with_shaper(
                            &mut shape,
                            candidate,
                            ADDRESS_BAR_FONT_SIZE,
                        )
                    },
                );
                push_selection_overlay(
                    &search_visual,
                    true,
                    control.disabled,
                    2,
                    &mut overlay.primitives,
                );
                if query_text.is_empty() {
                    let ph_glyphs = shape(
                        BREADCRUMB_DROPDOWN_SEARCH_PLACEHOLDER,
                        Vec2::new(search_text_rect.origin.x, text_y),
                        ADDRESS_BAR_FONT_SIZE,
                    );
                    if !ph_glyphs.is_empty() {
                        emit_glyphs(
                            &ph_glyphs,
                            Token::TEXT_SECONDARY,
                            3,
                            &mut overlay.primitives,
                            &mut overlay.payloads,
                        );
                    }
                } else {
                    let scrolled_x = search_text_rect.origin.x
                        - state.breadcrumb_dropdown_search_core.scroll_x();
                    let q_glyphs = shape(
                        query_text,
                        Vec2::new(scrolled_x, text_y),
                        ADDRESS_BAR_FONT_SIZE,
                    );
                    if !q_glyphs.is_empty() {
                        emit_glyphs(
                            &q_glyphs,
                            Token::TEXT_PRIMARY,
                            3,
                            &mut overlay.primitives,
                            &mut overlay.payloads,
                        );
                    }
                }
                push_caret_and_preedit_overlays(
                    &search_visual,
                    true,
                    state.breadcrumb_dropdown_search_core.preedit().is_some(),
                    control.disabled,
                    3,
                    &mut overlay.primitives,
                );
                let sb_sub =
                    address_bar_sub_node(node, AddressBarHitKind::BreadcrumbDropdownSearchBox);
                overlay.with_sub_control(
                    sb_sub,
                    HitRegion::new(sb_sub, LAYER, 2, sb_r).with_cursor(CursorKind::Text),
                    A11yNode::new(Role::SearchInput, "Filter folders", sb_r),
                    false,
                );
                out.push_focus_node(
                    FocusNode::new(FocusId::new(sb_sub))
                        .with_text_input(TextInputMode::active_with_cursor_area(
                            true,
                            [sb_r.origin.x, sb_r.origin.y, sb_r.size.x, sb_r.size.y],
                        ))
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::SEARCH),
                );
            }

            if let Some(empty_r) = bdd.empty_rect {
                let empty_label = desc.effective_breadcrumb_dropdown_empty_label(is_filtering);
                if !empty_label.is_empty() {
                    let empty_y =
                        empty_r.origin.y + (empty_r.height() - ADDRESS_BAR_FONT_SIZE) * 0.5;
                    let empty_glyphs = shape(
                        empty_label,
                        Vec2::new(empty_r.origin.x + 10.0, empty_y),
                        ADDRESS_BAR_FONT_SIZE,
                    );
                    if !empty_glyphs.is_empty() {
                        emit_glyphs(
                            &empty_glyphs,
                            Token::TEXT_SECONDARY,
                            2,
                            &mut overlay.primitives,
                            &mut overlay.payloads,
                        );
                    }
                }
            }

            let bdd_has_any_icon = desc
                .breadcrumb_dropdown_items
                .iter()
                .any(|item| item.widget_icon != WidgetIcon::None);
            let bdd_has_current = desc
                .breadcrumb_dropdown_items
                .iter()
                .any(|item| item.is_current);
            for &(item_idx, row_r) in &bdd.visible_items {
                let item_kind = AddressBarHitKind::BreadcrumbDropdownItem(item_idx);
                let bdd_item = desc.breadcrumb_dropdown_items.get(item_idx);
                let is_current = bdd_item.is_some_and(|item| item.is_current);
                let is_pressed = state.pressed_hit == Some(item_kind)
                    || (state.hovered_hit == Some(item_kind)
                        && control.phase == PointerPhase::Pressed);
                let is_highlighted = state.breadcrumb_dropdown_highlighted == Some(item_idx);
                let is_indicator_row = is_current || (!bdd_has_current && is_highlighted);
                let row_fill = if is_pressed {
                    Token::PRESSED
                } else if is_indicator_row {
                    Token::NAV_SELECTED
                } else if is_highlighted || state.hovered_hit == Some(item_kind) {
                    Token::HOVER
                } else {
                    Token::NONE
                };
                if let Some(highlight) = bdd_item.and_then(|item| item.border_highlight) {
                    overlay.primitives.push(outlined(
                        row_r,
                        INNER_RADIUS,
                        row_fill,
                        highlight,
                        1.5,
                        0.0,
                        1,
                    ));
                } else {
                    overlay
                        .primitives
                        .push(surface(row_r, INNER_RADIUS, row_fill, 1));
                }
                if let Some(tint_token) = bdd_item.and_then(|item| item.tint_fill) {
                    let mut tint = surface(row_r, INNER_RADIUS, tint_token, 1);
                    tint.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, 0.10);
                    overlay.primitives.push(tint);
                }
                push_selection_indicator(
                    &mut overlay.primitives,
                    row_r,
                    SelectionIndicatorState::new(
                        is_indicator_row,
                        is_pressed,
                        control.disabled,
                        false,
                    ),
                    2,
                );
                if let Some(item) = bdd_item {
                    let row_layout = compute_dropdown_row_content_layout(
                        row_r,
                        bdd_has_any_icon,
                        item.trailing_icon.is_some(),
                        false,
                    );
                    if let Some(icon_r) = row_layout.icon_rect {
                        if item.widget_icon != WidgetIcon::None {
                            push_widget_icon_command_with_opacity(
                                &item.widget_icon,
                                icon_r,
                                DROPDOWN_ICON_SIZE,
                                Token::TEXT_PRIMARY,
                                item.opacity,
                                control.disabled,
                                2,
                                &mut overlay.icons,
                            );
                            push_icon_badge_command(
                                item.icon_badge,
                                icon_r,
                                Token::TEXT_PRIMARY,
                                control.disabled,
                                2,
                                &mut overlay.icons,
                            );
                        }
                    }
                    if let (Some(ti_r), Some((ti_icon, ti_color))) =
                        (row_layout.trailing_icon_rect, item.trailing_icon)
                    {
                        overlay.icons.push(IconDrawCommand::centered(
                            IconSource::fluent(ti_icon),
                            ti_r,
                            DROPDOWN_TRAILING_ICON_SIZE,
                            IconRenderOptions::new(ti_color.unwrap_or(Token::TEXT_SECONDARY))
                                .with_opacity(1.0)
                                .with_disabled(control.disabled)
                                .with_z(2),
                        ));
                    }
                    if is_filtering
                        && let Some(resolved) =
                            resolved_items.iter().find(|r| r.original_index == item_idx)
                    {
                        let text_r = row_layout.text_rect;
                        if text_r.width() > 0.0 && !item.label.is_empty() {
                            let elided = elide_text_with_measure(
                                &item.label,
                                text_r.width(),
                                ElideMode::End,
                                |candidate| {
                                    measure_text_advance_with_shaper(
                                        &mut shape,
                                        candidate,
                                        ADDRESS_BAR_FONT_SIZE,
                                    )
                                },
                            );
                            let clipped_ranges: Vec<(usize, usize)> = if elided.was_elided {
                                let kept_chars = elided
                                    .display
                                    .chars()
                                    .count()
                                    .saturating_sub(ELLIPSIS.chars().count());
                                resolved
                                    .label_char_ranges
                                    .iter()
                                    .filter_map(|&(start, end)| {
                                        let s = start.min(kept_chars);
                                        let e = end.min(kept_chars);
                                        (s < e).then_some((s, e))
                                    })
                                    .collect()
                            } else {
                                resolved.label_char_ranges.clone()
                            };
                            let base_style = TextStyle::sized(ADDRESS_BAR_FONT_SIZE);
                            let spans = build_highlight_spans(
                                &elided.display,
                                &clipped_ranges,
                                base_style,
                                Token::TEXT_PRIMARY,
                                Token::PRIMARY,
                                Some(Token::PRIMARY_SOFT),
                            );
                            let text_y =
                                text_r.origin.y + (text_r.height() - ADDRESS_BAR_FONT_SIZE) * 0.5;
                            let mut cursor_x = text_r.origin.x;
                            for span in &spans {
                                if let Some(slice) = elided.display.get(span.range.clone())
                                    && !slice.is_empty()
                                {
                                    let trimmed_end = slice.trim_end_matches(char::is_whitespace);
                                    let trailing_w = trailing_whitespace_advance(
                                        slice.get(trimmed_end.len()..).unwrap_or(""),
                                        ADDRESS_BAR_FONT_SIZE,
                                    );
                                    let span_glyphs = if trimmed_end.is_empty() {
                                        Vec::new()
                                    } else {
                                        shape(
                                            slice,
                                            Vec2::new(cursor_x, text_y),
                                            ADDRESS_BAR_FONT_SIZE,
                                        )
                                    };
                                    let glyph_advance = span_glyphs
                                        .iter()
                                        .map(|g| g.rect.max().x - cursor_x)
                                        .fold(0.0f32, f32::max);
                                    let advance = if trimmed_end.is_empty() {
                                        trailing_w
                                    } else if span_glyphs.is_empty() {
                                        estimate_address_bar_text_width(
                                            trimmed_end,
                                            ADDRESS_BAR_FONT_SIZE,
                                        ) + trailing_w
                                    } else {
                                        glyph_advance + trailing_w
                                    };
                                    if let Some(SpanColor::Token(bg_token)) = span.background
                                        && advance > 0.0
                                    {
                                        let cap_h = (ADDRESS_BAR_FONT_SIZE + 4.0)
                                            .min(text_r.height().max(0.0));
                                        let cap_y =
                                            text_r.origin.y + (text_r.height() - cap_h) * 0.5;
                                        let cap_x = (cursor_x - 1.5).max(text_r.origin.x);
                                        let cap_max_x =
                                            (cursor_x + advance + 1.5).min(text_r.max().x);
                                        let cap_w = (cap_max_x - cap_x).max(0.0);
                                        if cap_w > 0.0 && cap_h > 0.0 {
                                            overlay.primitives.push(surface(
                                                Rect::new(cap_x, cap_y, cap_w, cap_h),
                                                3.0,
                                                bg_token,
                                                2,
                                            ));
                                        }
                                    }
                                    if !span_glyphs.is_empty() {
                                        let span_token = match span.color {
                                            SpanColor::Token(t) => t,
                                            SpanColor::Rgba(_) => Token::TEXT_PRIMARY,
                                        };
                                        emit_glyphs(
                                            &span_glyphs,
                                            span_token,
                                            3,
                                            &mut overlay.primitives,
                                            &mut overlay.payloads,
                                        );
                                    }
                                    cursor_x += advance;
                                }
                            }
                        }
                    }
                }
                let item_sub = address_bar_sub_node(node, item_kind);
                let item_label = desc
                    .breadcrumb_dropdown_items
                    .get(item_idx)
                    .map_or("", |item| item.label.as_str());
                overlay.with_sub_control(
                    item_sub,
                    HitRegion::new(item_sub, LAYER, 1, row_r).with_cursor(CursorKind::Pointer),
                    A11yNode::new(
                        Role::ListItem,
                        if item_label.is_empty() {
                            "Folder"
                        } else {
                            item_label
                        },
                        row_r,
                    )
                    .clickable()
                    .with_position_in_set(item_idx + 1, desc.breadcrumb_dropdown_items.len()),
                    true,
                );
            }
            let bdd_overlay_insert_idx = out.overlays.len();
            if let Some(footer) = desc.breadcrumb_dropdown_footer.as_ref() {
                let mut hover_copy = state.breadcrumb_dropdown_shortcut_popover;
                let mut kb_rect_copy = state.breadcrumb_dropdown_footer_keyboard_rect;
                let viewport = desc
                    .viewport
                    .unwrap_or_else(|| Rect::new(0.0, 0.0, 1280.0, 720.0));
                emit_input_dropdown_footer_and_popover_with_shaper(
                    overlay_key,
                    &mut overlay,
                    bdd.popup_rect,
                    footer,
                    viewport,
                    &mut hover_copy,
                    &mut kb_rect_copy,
                    &mut out,
                    &mut shape,
                );
            }
            out.overlays.insert(bdd_overlay_insert_idx, overlay);
        }

        if let Some((dd_mode, dd_count)) = state.active_dropdown_info(desc) {
            if let Some(dd) = layout.compute_dropdown_layout_for_count(
                desc,
                dd_mode,
                dd_count,
                state.dropdown_open,
            ) {
                let use_mem_history = dd_mode == AddressBarDropdownMode::History
                    && (state.last_desc_history == desc.history_paths
                        || (desc.history_paths.is_empty()
                            && !state.path_search.history.is_empty()));
                let fallback_items = desc
                    .active_dropdown_items(state.editing)
                    .map_or(&[][..], |(_, slice)| slice);
                let overlay_key = address_bar_dropdown_overlay_key(node);
                let mut overlay = crate::OverlaySurface::menu(overlay_key, dd.popup_rect)
                    .with_surface_chrome(
                        SurfaceChrome::overlay(dd.popup_rect, 0)
                            .with_node(overlay_key)
                            .with_radius(ACRYLIC_OVERLAY_RADIUS)
                            .with_shadow(ACRYLIC_OVERLAY_SHADOW)
                            .with_override_opt(desc.surface_override),
                    )
                    .with_motion(crate::overlay::OverlayMotionKind::PopupSlide)
                    .with_placement(dd.chosen_placement);
                overlay.hits.push(
                    HitRegion::new(overlay_key, LAYER, 0, dd.popup_rect)
                        .with_cursor(CursorKind::Default),
                );
                let structured_items = desc.active_dropdown_structured_items(dd_mode);
                let dd_has_any_icon = structured_items.is_some_and(|list| {
                    list.iter().any(|item| item.widget_icon != WidgetIcon::None)
                });
                for (idx, &row_r) in dd.item_rects.iter().enumerate() {
                    let item_kind = AddressBarHitKind::DropdownItem(idx);
                    let is_pressed = state.pressed_hit == Some(item_kind)
                        || (state.hovered_hit == Some(item_kind)
                            && control.phase == PointerPhase::Pressed);
                    let is_selected = state.dropdown_highlighted == Some(idx);
                    let is_hovered = state.hovered_hit == Some(item_kind);
                    emit_input_dropdown_row_highlight_with_indicator(
                        &mut overlay,
                        row_r,
                        is_selected,
                        is_hovered,
                        is_pressed,
                        SelectionIndicatorState::new(
                            is_selected,
                            is_pressed,
                            control.disabled,
                            false,
                        ),
                        1,
                    );
                    if let Some(item) = structured_items.and_then(|list| list.get(idx)) {
                        if let Some(tint_token) = item.tint_fill {
                            let mut tint = surface(row_r, INNER_RADIUS, tint_token, 1);
                            tint.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, 0.10);
                            overlay.primitives.push(tint);
                        }
                        if let Some(highlight) = item.border_highlight {
                            overlay.primitives.push(outlined(
                                row_r,
                                INNER_RADIUS,
                                Token::NONE,
                                highlight,
                                1.5,
                                0.0,
                                1,
                            ));
                        }
                        let row_layout = compute_dropdown_row_content_layout(
                            row_r,
                            dd_has_any_icon,
                            item.trailing_icon.is_some(),
                            dd_mode == AddressBarDropdownMode::History,
                        );
                        if let Some(icon_r) = row_layout.icon_rect {
                            if item.widget_icon != WidgetIcon::None {
                                push_widget_icon_command_with_opacity(
                                    &item.widget_icon,
                                    icon_r,
                                    DROPDOWN_ICON_SIZE,
                                    Token::TEXT_PRIMARY,
                                    item.opacity,
                                    control.disabled,
                                    2,
                                    &mut overlay.icons,
                                );
                                push_icon_badge_command(
                                    item.icon_badge,
                                    icon_r,
                                    Token::TEXT_PRIMARY,
                                    control.disabled,
                                    2,
                                    &mut overlay.icons,
                                );
                            }
                        }
                        if let (Some(ti_r), Some((ti_icon, ti_color))) =
                            (row_layout.trailing_icon_rect, item.trailing_icon)
                        {
                            overlay.icons.push(IconDrawCommand::centered(
                                IconSource::fluent(ti_icon),
                                ti_r,
                                DROPDOWN_TRAILING_ICON_SIZE,
                                IconRenderOptions::new(ti_color.unwrap_or(Token::TEXT_SECONDARY))
                                    .with_opacity(1.0)
                                    .with_disabled(control.disabled)
                                    .with_z(2),
                            ));
                        }
                    }
                    let item_sub = address_bar_sub_node(node, item_kind);
                    let item_label = if use_mem_history {
                        state
                            .path_search
                            .history
                            .get(idx)
                            .map_or("", |entry| entry.title.as_str())
                    } else {
                        fallback_items.get(idx).map_or("", String::as_str)
                    };
                    overlay.with_sub_control(
                        item_sub,
                        HitRegion::new(item_sub, LAYER, 1, row_r).with_cursor(CursorKind::Pointer),
                        A11yNode::new(
                            Role::ListItem,
                            if item_label.is_empty() {
                                "Path"
                            } else {
                                item_label
                            },
                            row_r,
                        )
                        .clickable()
                        .with_position_in_set(idx + 1, dd_count),
                        true,
                    );
                    if dd_mode == AddressBarDropdownMode::History {
                        let del_rect = dropdown_history_delete_rect(row_r);
                        let del_kind = AddressBarHitKind::DropdownHistoryDelete(idx);
                        let del_fill = if state.pressed_hit == Some(del_kind)
                            || (state.hovered_hit == Some(del_kind)
                                && control.phase == PointerPhase::Pressed)
                        {
                            Token::PRESSED
                        } else if state.hovered_hit == Some(del_kind) {
                            Token::HOVER
                        } else {
                            Token::NONE
                        };
                        overlay
                            .primitives
                            .push(surface(del_rect, INNER_RADIUS, del_fill, 2));
                        overlay.icons.push(IconDrawCommand::centered(
                            IconSource::fluent(FluentIcon::Close),
                            del_rect,
                            12.0,
                            IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(3),
                        ));
                        let del_sub = address_bar_sub_node(node, del_kind);
                        overlay.with_sub_control(
                            del_sub,
                            HitRegion::new(del_sub, LAYER, 3, del_rect)
                                .with_cursor(CursorKind::Pointer),
                            A11yNode::new(Role::Button, "Delete history item", del_rect)
                                .clickable(),
                            true,
                        );
                    }
                }
                if !dropdown_glyphs.is_empty() {
                    emit_glyphs(
                        dropdown_glyphs,
                        Token::TEXT_PRIMARY,
                        2,
                        &mut overlay.primitives,
                        &mut overlay.payloads,
                    );
                }
                let overlay_insert_idx = out.overlays.len();
                if let Some(footer) = desc.dropdown_footer.as_ref() {
                    let mut hover_copy = state.dropdown_shortcut_popover;
                    let mut kb_rect_copy = state.dropdown_footer_keyboard_rect;
                    let viewport = desc
                        .viewport
                        .unwrap_or_else(|| Rect::new(0.0, 0.0, 1280.0, 720.0));
                    emit_input_dropdown_footer_and_popover_with_shaper(
                        node,
                        &mut overlay,
                        dd.popup_rect,
                        footer,
                        viewport,
                        &mut hover_copy,
                        &mut kb_rect_copy,
                        &mut out,
                        &mut shape,
                    );
                }
                out.overlays.insert(overlay_insert_idx, overlay);
            }
        }

        if let Some(sr) = layout.search_rect {
            let search_sub = address_bar_sub_node(node, AddressBarHitKind::SearchBox);
            let search_label = if desc.search_placeholder.is_empty() {
                "Search"
            } else {
                desc.search_placeholder.as_str()
            };
            out.with_sub_control(
                search_sub,
                HitRegion::new(search_sub, LAYER, u32::from(z) + 1, sr).with_cursor(
                    if layout.search_collapsed {
                        CursorKind::Pointer
                    } else {
                        CursorKind::Text
                    },
                ),
                A11yNode::new(Role::SearchInput, search_label, sr),
                false,
            );
            let search_mode = if layout.search_collapsed {
                TextInputMode::None
            } else {
                TextInputMode::active_with_cursor_area(
                    true,
                    [sr.origin.x, sr.origin.y, sr.size.x, sr.size.y],
                )
            };
            out.push_focus_node(
                FocusNode::new(FocusId::new(search_sub))
                    .with_text_input(search_mode)
                    .with_shortcut_context(unbound_input::commands::builtin_contexts::SEARCH),
            );
            if let Some(clear_r) = layout.search_clear_rect {
                if !state.search_core.text().is_empty() {
                    let clear_sub = address_bar_sub_node(node, AddressBarHitKind::SearchClear);
                    out.with_sub_control(
                        clear_sub,
                        HitRegion::new(clear_sub, LAYER, u32::from(z) + 2, clear_r)
                            .with_cursor(CursorKind::Pointer),
                        A11yNode::new(Role::Button, "Clear search", clear_r).clickable(),
                        true,
                    );
                }
            }
        }
    }

    out.end_focus_scope();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_desc() -> AddressBarDesc {
        AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 840.0, ADDRESS_BAR_HEIGHT),
            "C:/Workspace/Assets/Shaders",
            vec![
                PathSegment::new("C:", "C:/").with_icon(FluentIcon::Folder),
                PathSegment::new("Workspace", "C:/Workspace"),
                PathSegment::new("Assets", "C:/Workspace/Assets"),
                PathSegment::new("Shaders", "C:/Workspace/Assets/Shaders").with_subfolders(false),
            ],
        )
        .with_nav_state(true, false, true)
        .with_search("Search Shaders")
    }

    #[test]
    fn address_bar_keeps_constant_primitives_across_24_states() {
        let desc = sample_desc();
        for editing in [false, true] {
            let mut ab_state = AddressBarState::new();
            if editing {
                ab_state.begin_edit(&desc.full_path());
            }
            let base = emit_address_bar(1, &desc, &ab_state, ControlState::default(), &[])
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
                            let control = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let count = emit_address_bar(1, &desc, &ab_state, control, &[])
                                .primitives
                                .len();
                            assert_eq!(
                                count, base,
                                "primitive count drifted in editing={editing} state={control:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn nav_buttons_are_outside_address_box_and_respect_disabled_state() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        let back_r = layout.back_rect.expect("back button");
        let fwd_r = layout.forward_rect.expect("forward button");
        let up_r = layout.up_rect.expect("up button");
        let ref_r = layout.refresh_rect.expect("refresh button");

        assert!(ref_r.max().x < layout.address_rect.origin.x);

        let mut state = AddressBarState::new();
        assert!(state.handle_click(&desc, back_r.center()));
        assert!(
            !state.handle_click(&desc, fwd_r.center()),
            "disabled forward button must not emit event"
        );
        assert!(state.handle_click(&desc, up_r.center()));
        assert!(state.handle_click(&desc, ref_r.center()));

        assert_eq!(
            state.drain_events(),
            vec![
                AddressBarEvent::NavigateBack,
                AddressBarEvent::NavigateUp,
                AddressBarEvent::Refresh,
            ]
        );
    }

    #[test]
    fn segments_click_and_chevrons_emit_anchor_rect_and_overflow_folds() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        assert_eq!(layout.overflow_count, 0);
        assert_eq!(layout.segments.len(), 4);
        assert!(layout.segments[3].chevron_rect.is_none());

        let mut state = AddressBarState::new();
        assert!(state.handle_click(&desc, layout.segments[1].label_rect.center()));
        let chev_r = layout.segments[1].chevron_rect.expect("chevron");
        assert!(state.handle_click(&desc, chev_r.center()));

        assert_eq!(
            state.drain_events(),
            vec![
                AddressBarEvent::SegmentClicked {
                    index: 1,
                    path: "C:/Workspace".to_owned(),
                },
                AddressBarEvent::SubfolderMenuRequested {
                    index: 1,
                    path: "C:/Workspace".to_owned(),
                    anchor_rect: rect_to_i32(chev_r),
                },
            ]
        );

        let mut narrow = desc.clone();
        narrow.rect = Rect::new(0.0, 0.0, 320.0, ADDRESS_BAR_HEIGHT);
        narrow.show_search = false;
        let narrow_layout = compute_layout(&narrow);
        assert!(narrow_layout.overflow_count > 0);
        let ov_r = narrow_layout.overflow_rect.expect("overflow button");
        assert!(state.handle_click(&narrow, ov_r.center()));
        assert!(matches!(
            state.drain_events().as_slice(),
            [AddressBarEvent::SubfolderMenuRequested { index: 0, .. }]
        ));
    }

    #[test]
    fn blank_click_and_ctrl_l_enter_edit_mode_with_enter_and_esc() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        let mut state = AddressBarState::new();

        assert!(state.handle_click(&desc, layout.edit_trigger_rect.center()));
        assert!(state.editing);
        assert_eq!(state.edit_core.text(), "C:/Workspace/Assets/Shaders");
        assert_eq!(
            state.edit_core.selected_text(),
            Some("C:/Workspace/Assets/Shaders")
        );

        assert!(state.handle_key(&desc, KeyChord::named("Escape")));
        assert!(!state.editing);
        assert_eq!(state.drain_events(), vec![AddressBarEvent::EditCancelled]);

        assert!(
            state
                .handle_command(
                    &desc,
                    &unbound_input::CommandId::new(
                        unbound_input::commands::builtin_commands::ADDRESS_BAR_FOCUS
                    ),
                )
                .handled
        );
        assert!(state.editing);
        state.handle_text_event(&desc, &TextInputEvent::Insert("D:/Projects".to_owned()));
        assert!(state.handle_key(&desc, KeyChord::named("Enter")));
        assert!(!state.editing);
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::PathSubmitted("D:/Projects".to_owned())]
        );
    }

    #[test]
    fn inline_search_box_typing_submit_and_clear() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        let sr = layout.search_rect.expect("search box");
        let clear_r = layout.search_clear_rect.expect("clear button");
        let mut state = AddressBarState::new();

        assert!(state.handle_click(&desc, sr.center()));
        assert!(state.search_focused);

        assert!(state.handle_key(&desc, KeyChord::character('p')));
        assert!(state.handle_key(&desc, KeyChord::character('b')));
        assert!(state.handle_key(&desc, KeyChord::character('r')));
        assert!(state.handle_key(&desc, KeyChord::named("Enter")));

        assert_eq!(
            state.drain_events(),
            vec![
                AddressBarEvent::SearchChanged("p".to_owned()),
                AddressBarEvent::SearchChanged("pb".to_owned()),
                AddressBarEvent::SearchChanged("pbr".to_owned()),
                AddressBarEvent::SearchSubmitted("pbr".to_owned()),
            ]
        );

        assert!(state.handle_click(&desc, clear_r.center()));
        assert!(state.search_core.text().is_empty());
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::SearchChanged(String::new())]
        );
    }

    #[test]
    fn legacy_address_bar_api_remains_compatible() {
        let desc = AddressBarDesc::new(
            Rect::new(0.0, 0.0, 360.0, 34.0),
            vec!["Workspace".to_owned(), "Assets".to_owned()],
        );
        assert_eq!(desc.full_path(), "Workspace/Assets");
        let mut state = AddressBarState::new();
        state.begin_edit(&desc.full_path());
        assert_eq!(state.commit_edit(), vec!["Workspace", "Assets"]);
    }

    #[test]
    fn default_z_is_above_container_surface_layer() {
        let legacy = AddressBarDesc::new(
            Rect::new(0.0, 0.0, 600.0, ADDRESS_BAR_HEIGHT),
            vec!["C:".to_owned(), "Workspace".to_owned()],
        );
        let structured = sample_desc();
        assert!(
            legacy.z >= 400,
            "legacy default z must be >= 400, got {}",
            legacy.z
        );
        assert!(
            structured.z >= 400,
            "structured default z must be >= 400, got {}",
            structured.z
        );
        assert_eq!(legacy.z, 450);
        assert_eq!(structured.z, 450);
    }

    #[test]
    fn win11_borderless_pill_and_right_search_icon_are_default() {
        let desc = sample_desc();
        assert_eq!(desc.chrome_style, AddressBarChromeStyle::BorderlessPill);
        assert_eq!(desc.search_icon_placement, SearchIconPlacement::Right);

        let layout = compute_layout(&desc);
        let sr = layout.search_rect.expect("search rect");
        let icon_r = layout.search_icon_rect.expect("search icon rect");
        let clear_r = layout.search_clear_rect.expect("search clear rect");

        assert!(
            icon_r.origin.x > sr.center().x && icon_r.max().x <= sr.max().x,
            "default search icon must be on the right side of search box"
        );
        assert!(
            clear_r.max().x <= icon_r.origin.x,
            "clear button must sit to the left of right-aligned search icon"
        );
        let text_r = layout
            .search_text_rect(true)
            .expect("search text rect with clear");
        assert!(
            text_r.origin.x >= sr.origin.x && text_r.max().x <= clear_r.origin.x,
            "search text rect must fit to the left of clear button"
        );

        let state = AddressBarState::new();
        let out = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        let addr_prim = out
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - layout.address_rect.origin.x).abs() < 0.5
                    && (p.size[0] - layout.address_rect.size.x).abs() < 0.5
            })
            .expect("address container primitive");
        assert_eq!(
            addr_prim.fill_token_or_uv,
            u32::from(Token::PILL_INPUT_FILL.raw())
        );
        assert_eq!(addr_prim.border_token_or_tex, u32::from(Token::NONE.raw()));
        assert_eq!(addr_prim.border_width, 0);

        let search_prim = out
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - sr.origin.x).abs() < 0.5 && (p.size[0] - sr.size.x).abs() < 0.5
            })
            .expect("search container primitive");
        assert_eq!(
            search_prim.fill_token_or_uv,
            u32::from(Token::PILL_INPUT_FILL.raw())
        );
        assert_eq!(
            search_prim.border_token_or_tex,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(search_prim.border_width, 0);

        let outlined_desc = desc
            .clone()
            .with_chrome_style(AddressBarChromeStyle::Outlined);
        let outlined_out =
            emit_address_bar(1, &outlined_desc, &state, ControlState::default(), &[]);
        let outlined_addr = outlined_out
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - layout.address_rect.origin.x).abs() < 0.5
                    && (p.size[0] - layout.address_rect.size.x).abs() < 0.5
            })
            .expect("outlined address primitive");
        assert!(outlined_addr.border_width > 0);
        assert_ne!(
            outlined_addr.border_token_or_tex,
            u32::from(Token::NONE.raw())
        );
    }

    #[test]
    fn search_icon_is_on_left_and_text_region_stays_inside_search_box() {
        let desc = sample_desc().with_search_icon_placement(SearchIconPlacement::Left);
        let layout = compute_layout(&desc);
        let sr = layout.search_rect.expect("search rect");
        let icon_r = layout.search_icon_rect.expect("search icon rect");
        let clear_r = layout.search_clear_rect.expect("search clear rect");

        assert!(!layout.search_collapsed);
        assert!(
            icon_r.origin.x >= sr.origin.x && icon_r.max().x < sr.center().x,
            "search icon must be positioned on the left side of search box"
        );
        assert!(
            clear_r.origin.x > sr.center().x && clear_r.max().x <= sr.max().x,
            "clear button must be positioned on the right side of search box"
        );
        let text_left = icon_r.max().x + 6.0;
        let text_right = clear_r.origin.x - 4.0;
        assert!(
            text_left < text_right && text_right <= sr.max().x,
            "search text region [{text_left}, {text_right}] must fit inside search_rect"
        );

        let mut narrow = desc.clone();
        narrow.rect = Rect::new(0.0, 0.0, 360.0, ADDRESS_BAR_HEIGHT);
        let narrow_layout = compute_layout(&narrow);
        assert!(narrow_layout.search_collapsed);
        assert!(narrow_layout.search_clear_rect.is_none());
        let collapsed_sr = narrow_layout.search_rect.expect("collapsed search rect");
        let collapsed_icon = narrow_layout.search_icon_rect.expect("collapsed icon");
        assert!((collapsed_icon.center().x - collapsed_sr.center().x).abs() < 0.5);
    }

    #[test]
    fn root_chevron_rect_sits_between_root_icon_and_first_segment() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        let rc = layout.root_chevron_rect.expect("root chevron rect");
        let first_seg = layout.segments.first().expect("first segment");
        assert!(
            rc.origin.x >= layout.root_icon_rect.max().x,
            "root chevron must follow root icon"
        );
        assert!(
            rc.max().x <= first_seg.label_rect.origin.x,
            "root chevron must precede first segment"
        );
    }

    #[test]
    fn cjk_segment_expands_beyond_legacy_220px_cap_when_bar_has_room() {
        let cjk_short = "\u{6B64}\u{7535}\u{8111}";
        let ascii_short = "abc";
        let cjk_long = "\u{672C}\u{5730}\u{78C1}\u{76D8}\u{5DE5}\u{4F5C}\u{533A}\u{8D44}\u{6E90}\u{7BA1}\u{7406}\u{5668}\u{957F}\u{76EE}\u{5F55}\u{540D}\u{79F0}\u{6D4B}\u{8BD5}\u{7528}\u{4F8B}";

        let desc_cjk = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 900.0, ADDRESS_BAR_HEIGHT),
            cjk_short,
            vec![
                PathSegment::new(cjk_short, cjk_short),
                PathSegment::new(cjk_long, cjk_long).with_subfolders(false),
            ],
        )
        .without_search();
        let desc_ascii = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 900.0, ADDRESS_BAR_HEIGHT),
            ascii_short,
            vec![PathSegment::new(ascii_short, ascii_short)],
        )
        .without_search();

        let layout_cjk = compute_layout(&desc_cjk);
        let layout_ascii = compute_layout(&desc_ascii);
        assert!(
            layout_cjk.segments[0].label_rect.width()
                > layout_ascii.segments[0].label_rect.width() + 10.0,
            "CJK segment width must exceed same-char-count ASCII width"
        );
        assert_eq!(
            layout_cjk.overflow_count, 0,
            "wide address bar must keep all segments visible without overflow"
        );
        assert!(
            layout_cjk.segments[1].label_rect.width() > 300.0,
            "long CJK segment must expand to its natural width instead of clamping at 220px, got {}",
            layout_cjk.segments[1].label_rect.width()
        );
        assert!(
            layout_cjk.edit_trigger_rect.width() >= MIN_EDIT_TRIGGER_WIDTH - 2.1,
            "wide address bar must preserve trailing edit trigger room"
        );
    }

    #[test]
    fn long_mixed_segment_expands_in_wide_bar_and_clamps_to_available_width_when_narrow() {
        let root = "\u{6B64}\u{7535}\u{8111}";
        let mixed_long = "\u{9648}\u{81F4}\u{9038} - \u{5E7B}\u{60F3}\u{4E50}\u{56ED} Fantasyland [2024-07-01] (FLAC)";

        let wide_desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 1280.0, ADDRESS_BAR_HEIGHT),
            mixed_long,
            vec![
                PathSegment::new(root, root),
                PathSegment::new("Lib (D:)", "D:\\"),
                PathSegment::new("Music", "D:\\Music"),
                PathSegment::new(mixed_long, "D:\\Music\\Album").with_subfolders(false),
            ],
        );
        let wide_layout = compute_layout(&wide_desc);
        assert_eq!(wide_layout.overflow_count, 0);
        let last_wide = wide_layout.segments.last().expect("last segment");
        let expected_natural = estimate_segment_label_width(mixed_long);
        assert!(
            (last_wide.label_rect.width() - expected_natural).abs() < 0.01,
            "wide bar must allocate full natural width {expected_natural}, got {}",
            last_wide.label_rect.width()
        );
        assert!(
            last_wide.label_rect.width() > 320.0,
            "mixed CJK+ASCII album folder must not truncate at 220px"
        );

        let narrow_desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 420.0, ADDRESS_BAR_HEIGHT),
            mixed_long,
            vec![
                PathSegment::new(root, root),
                PathSegment::new("Lib (D:)", "D:\\"),
                PathSegment::new("Music", "D:\\Music"),
                PathSegment::new(mixed_long, "D:\\Music\\Album").with_subfolders(false),
            ],
        )
        .without_search();
        let narrow_layout = compute_layout(&narrow_desc);
        assert!(narrow_layout.overflow_count > 0);
        let last_narrow = narrow_layout.segments.last().expect("narrow last segment");
        assert!(
            last_narrow.label_rect.max().x
                <= narrow_layout.address_rect.max().x - MIN_EDIT_TRIGGER_WIDTH + 0.01,
            "narrow bar segment must stay within address_rect minus edit trigger width"
        );
        assert!(
            last_narrow.label_rect.width() < expected_natural,
            "narrow bar must clamp oversized segment to remaining width"
        );
    }

    #[test]
    fn wide_uppercase_ascii_and_trailing_icon_segments_reserve_full_text_width() {
        let upper = "ARCHIVE_2026_FINAL_MASTER_RELEASE";
        let lower = "archive_2026_final_master_release";
        assert!(
            estimate_segment_label_width(upper) > estimate_segment_label_width(lower) + 20.0,
            "uppercase ASCII estimate must exceed same-length lowercase estimate"
        );

        let desc_plain = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 1000.0, ADDRESS_BAR_HEIGHT),
            upper,
            vec![PathSegment::new(upper, upper).with_subfolders(false)],
        )
        .without_search();
        let desc_icon = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 1000.0, ADDRESS_BAR_HEIGHT),
            upper,
            vec![
                PathSegment::new(upper, upper)
                    .with_subfolders(false)
                    .with_trailing_icon(Some((FluentIcon::Lock, None))),
            ],
        )
        .without_search();

        let plain_layout = compute_layout(&desc_plain);
        let icon_layout = compute_layout(&desc_icon);
        let plain_w = plain_layout.segments[0].text_rect().width();
        let icon_text_w = icon_layout.segments[0].text_rect().width();
        assert!(
            (icon_text_w - plain_w).abs() < 0.01,
            "segment with trailing icon must preserve full text_rect width ({plain_w}), got {icon_text_w}"
        );
        assert!(
            icon_layout.segments[0].label_rect.width() > 240.0,
            "segment with trailing icon must not clamp at legacy 240px cap"
        );
    }

    #[test]
    fn idle_segments_are_transparent_and_none_hover_does_not_highlight_nav_back() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        let mut state = AddressBarState::new();
        let hovered_control = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };

        let out = emit_address_bar(1, &desc, &state, hovered_control, &[]);
        let back_r = layout.back_rect.expect("back rect");
        let back_bg = out
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - back_r.origin.x).abs() < 0.5
                    && (p.local_pos[1] - back_r.origin.y).abs() < 0.5
                    && (p.size[0] - back_r.size.x).abs() < 0.5
            })
            .expect("back button surface");
        assert_eq!(
            back_bg.fill_token_or_uv,
            u32::from(Token::NONE.raw()),
            "NavBack must remain transparent when hovered_hit is None"
        );

        let seg0_r = layout.segments[0].label_rect;
        let seg0_bg = out
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - seg0_r.origin.x).abs() < 0.5
                    && (p.local_pos[1] - seg0_r.origin.y).abs() < 0.5
                    && (p.size[0] - seg0_r.size.x).abs() < 0.5
            })
            .expect("segment 0 surface");
        assert_eq!(
            seg0_bg.fill_token_or_uv,
            u32::from(Token::NONE.raw()),
            "unhovered breadcrumb segment must be transparent"
        );

        state.hovered_hit = Some(AddressBarHitKind::NavBack);
        let out_back_hover = emit_address_bar(1, &desc, &state, hovered_control, &[]);
        let back_bg_hover = out_back_hover
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - back_r.origin.x).abs() < 0.5
                    && (p.local_pos[1] - back_r.origin.y).abs() < 0.5
                    && (p.size[0] - back_r.size.x).abs() < 0.5
            })
            .expect("hovered back button surface");
        assert_eq!(
            back_bg_hover.fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );

        state.hovered_hit = Some(AddressBarHitKind::Segment(0));
        let pressed_control = ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        };
        let out_seg_pressed = emit_address_bar(1, &desc, &state, pressed_control, &[]);
        let seg0_bg_pressed = out_seg_pressed
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - seg0_r.origin.x).abs() < 0.5
                    && (p.local_pos[1] - seg0_r.origin.y).abs() < 0.5
                    && (p.size[0] - seg0_r.size.x).abs() < 0.5
            })
            .expect("pressed segment 0 surface");
        assert_eq!(
            seg0_bg_pressed.fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );
    }

    #[test]
    fn edit_and_search_overlays_emit_selection_caret_ime_and_secondary_placeholder() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        let mut state = AddressBarState::new();
        state.begin_edit(&desc.full_path());
        let edit_r = Rect::new(
            layout.root_icon_rect.max().x + 6.0,
            layout.address_rect.origin.y,
            240.0,
            layout.address_rect.size.y,
        );
        let sel_visual = compute_text_edit_visual(&state.edit_core, edit_r, true, |s| {
            s.chars().count() as f32 * 8.0
        });
        assert!(sel_visual.selection.is_some());
        let out_sel = emit_address_bar_with_visual(
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &[],
            &AddressBarTextVisual {
                edit_visual: sel_visual,
                ..AddressBarTextVisual::default()
            },
        );
        assert!(
            out_sel
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::SELECTION.raw())
                    && p.opacity() > 0.5),
            "active edit selection must emit visible Token::SELECTION overlay"
        );

        let _ = state.handle_text_event(
            &desc,
            &TextInputEvent::ImePreedit {
                text: "src".to_owned(),
                cursor: Some(3),
            },
        );
        let edit_visual = compute_text_edit_visual(&state.edit_core, edit_r, true, |s| {
            s.chars().count() as f32 * 8.0
        });
        assert!(edit_visual.preedit.is_some());
        assert!(edit_visual.caret_visible);

        let placeholder_quad = GlyphQuad {
            rect: Rect::new(580.0, 8.0, 8.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let visual = AddressBarTextVisual {
            edit_visual,
            ..AddressBarTextVisual::default()
        };
        let out = emit_address_bar_with_visual(
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &[placeholder_quad],
            &visual,
        );

        assert!(
            out.primitives.iter().any(|p| p.fill_token_or_uv
                == u32::from(Token::TEXT_SECONDARY.raw())
                && (p.local_pos[0] - 580.0).abs() < 0.5),
            "placeholder glyph must use Token::TEXT_SECONDARY"
        );
        assert!(
            out.primitives.iter().any(|p| p.fill_token_or_uv
                == u32::from(Token::PREEDIT_UNDERLINE.raw())
                && p.opacity() > 0.5),
            "active IME preedit must emit visible underline"
        );
        assert!(
            out.primitives.iter().any(|p| p.fill_token_or_uv
                == u32::from(Token::TEXT_PRIMARY.raw())
                && (p.size[0] - 1.5).abs() < 0.01
                && p.opacity() > 0.5),
            "active edit state must emit visible caret"
        );
    }

    #[test]
    fn compute_text_edit_visual_clamps_negative_height_and_chrome_skips_overlay_placeholders() {
        let state = AddressBarState::new();
        let neg_rect = Rect::new(10.0, 20.0, 120.0, -8.0);
        let visual = compute_text_edit_visual(&state.edit_core, neg_rect, true, |_| 0.0);
        assert!(
            visual.caret.size.y >= 0.0,
            "caret height must never be negative, got {}",
            visual.caret.size.y
        );
        assert!((visual.caret.origin.y - 20.0).abs() < 0.01);

        let desc = AddressBarDesc::new(
            Rect::new(0.0, 0.0, 760.0, ADDRESS_BAR_HEIGHT),
            vec!["C:".to_owned(), "Users".to_owned()],
        )
        .with_search("Search");
        let full = emit_address_bar_with_visual(
            1,
            &desc,
            &state,
            ControlState::default(),
            &[],
            &[],
            &AddressBarTextVisual::default(),
        );
        let chrome = emit_address_bar_chrome(1, &desc, &state, ControlState::default());
        assert_eq!(
            chrome.primitives.len() + 6,
            full.primitives.len(),
            "chrome output must omit the 6 redundant text overlay placeholder primitives"
        );
        assert_eq!(chrome.sub_hits.len(), full.sub_hits.len());
    }

    #[test]
    fn root_chevron_supports_hit_test_click_sub_control_and_hover_pressed_states() {
        let desc = sample_desc().with_chrome_style(AddressBarChromeStyle::Outlined);
        let layout = compute_layout(&desc);
        let rc_r = layout.root_chevron_rect.expect("root chevron rect");
        let mut state = AddressBarState::new();

        assert_eq!(
            state.hit_test(&desc, rc_r.center()),
            Some(AddressBarHitKind::RootChevron)
        );
        assert!(state.handle_click(&desc, rc_r.center()));
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::RootChevronDropdown {
                anchor_rect: rect_to_i32(rc_r),
            }]
        );

        let expected_sub = address_bar_sub_node(1, AddressBarHitKind::RootChevron);
        let out_idle = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        assert!(
            out_idle.sub_hits.iter().any(|h| h.node == expected_sub),
            "RootChevron must register a deterministic sub HitRegion"
        );

        state.close_breadcrumb_dropdown();
        state.hovered_hit = Some(AddressBarHitKind::RootChevron);
        let out_hover = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        let rc_hover = out_hover
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - rc_r.origin.x).abs() < 0.5
                    && (p.local_pos[1] - rc_r.origin.y).abs() < 0.5
                    && (p.size[0] - rc_r.size.x).abs() < 0.5
            })
            .expect("root chevron hover surface");
        assert_eq!(rc_hover.fill_token_or_uv, u32::from(Token::HOVER.raw()));

        let addr_border = out_hover
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - layout.address_rect.origin.x).abs() < 0.5
                    && (p.size[0] - layout.address_rect.size.x).abs() < 0.5
                    && p.border_token_or_tex != u32::from(Token::NONE.raw())
            })
            .expect("address box border");
        assert_eq!(
            addr_border.border_token_or_tex,
            u32::from(Token::OUTLINE_STRONG.raw())
        );

        state.pressed_hit = Some(AddressBarHitKind::RootChevron);
        let out_pressed = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        let rc_pressed = out_pressed
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - rc_r.origin.x).abs() < 0.5
                    && (p.local_pos[1] - rc_r.origin.y).abs() < 0.5
                    && (p.size[0] - rc_r.size.x).abs() < 0.5
            })
            .expect("root chevron pressed surface");
        assert_eq!(rc_pressed.fill_token_or_uv, u32::from(Token::PRESSED.raw()));
    }

    #[test]
    fn search_clear_renders_pressed_token_and_keeps_search_border_hovered() {
        let desc = sample_desc().with_chrome_style(AddressBarChromeStyle::Outlined);
        let layout = compute_layout(&desc);
        let sr = layout.search_rect.expect("search rect");
        let clear_r = layout.search_clear_rect.expect("search clear rect");

        let mut state = AddressBarState::new();
        state.search_core.set_text("shader");
        state.hovered_hit = Some(AddressBarHitKind::SearchClear);
        state.pressed_hit = Some(AddressBarHitKind::SearchClear);

        let out = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        let clear_surface = out
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - clear_r.origin.x).abs() < 0.5
                    && (p.local_pos[1] - clear_r.origin.y).abs() < 0.5
                    && (p.size[0] - clear_r.size.x).abs() < 0.5
            })
            .expect("search clear surface");
        assert_eq!(
            clear_surface.fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );

        let search_box = out
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - sr.origin.x).abs() < 0.5
                    && (p.size[0] - sr.size.x).abs() < 0.5
                    && p.border_token_or_tex != u32::from(Token::NONE.raw())
            })
            .expect("search box border");
        assert_eq!(
            search_box.border_token_or_tex,
            u32::from(Token::OUTLINE_STRONG.raw())
        );
    }

    #[test]
    fn path_segment_widget_icon_precedence_and_external_texture_emission() {
        let plain = PathSegment::new("Drive", "C:\\");
        assert_eq!(plain.effective_icon(), WidgetIcon::None);

        let vec_only = PathSegment::new("Drive", "C:\\").with_icon(FluentIcon::Drive);
        assert_eq!(
            vec_only.effective_icon(),
            WidgetIcon::fluent(FluentIcon::Drive)
        );

        let overridden = vec_only
            .clone()
            .with_widget_icon(WidgetIcon::external_texture(64));
        assert_eq!(
            overridden.effective_icon(),
            WidgetIcon::external_texture(64)
        );

        let desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 520.0, ADDRESS_BAR_HEIGHT),
            "C:\\Users",
            vec![overridden, PathSegment::new("Users", "C:\\Users")],
        );
        assert_eq!(desc.root_icon(), WidgetIcon::external_texture(64));

        let state = AddressBarState::new();
        let enabled = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        let cmd = enabled
            .icons
            .iter()
            .find(|c| c.source == IconSource::external_texture(64))
            .expect("address bar external root icon command");
        assert_eq!(cmd.options.size, Some(ROOT_ICON_SIZE));
        assert!(!cmd.options.disabled);

        let disabled = emit_address_bar(
            1,
            &desc,
            &state,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
        );
        let disabled_cmd = disabled
            .icons
            .iter()
            .find(|c| c.source == IconSource::external_texture(64))
            .expect("disabled address bar external root icon command");
        assert_eq!(disabled_cmd.options.size, Some(ROOT_ICON_SIZE));
        assert!(disabled_cmd.options.disabled);

        for nav_icon in [
            FluentIcon::ArrowLeft,
            FluentIcon::ArrowRight,
            FluentIcon::ArrowUp,
            FluentIcon::Refresh,
        ] {
            let nav_cmd = enabled
                .icons
                .iter()
                .find(|c| c.source == IconSource::fluent(nav_icon))
                .expect("address bar nav icon draw command");
            assert_eq!(
                nav_cmd.options.size,
                Some(16.0),
                "nav icon {nav_icon:?} must lock optical size to 16.0"
            );
        }
    }

    #[test]
    fn edit_clear_button_renders_in_edit_mode_clears_buffer_and_emits_event() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        let clear_r = layout.edit_clear_rect.expect("edit clear rect");
        let clear_sub = address_bar_sub_node(1, AddressBarHitKind::EditClear);

        let mut state = AddressBarState::new();
        assert_ne!(
            state.hit_test(&desc, clear_r.center()),
            Some(AddressBarHitKind::EditClear)
        );
        let out_idle = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        assert!(
            !out_idle.sub_hits.iter().any(|h| h.node == clear_sub),
            "EditClear sub-control must not be registered outside edit mode"
        );

        state.begin_edit(&desc.full_path());
        assert_eq!(
            state.hit_test(&desc, clear_r.center()),
            Some(AddressBarHitKind::EditClear)
        );
        let edit_text_r = layout.edit_text_rect(true);
        assert!(
            edit_text_r.max().x <= clear_r.origin.x,
            "edit text rect must stay to the left of edit clear button"
        );

        state.hovered_hit = Some(AddressBarHitKind::EditClear);
        state.pressed_hit = Some(AddressBarHitKind::EditClear);
        let out_edit = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        assert!(
            out_edit.sub_hits.iter().any(|h| h.node == clear_sub),
            "EditClear sub-control must be registered in active edit mode"
        );
        let clear_surface = out_edit
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - clear_r.origin.x).abs() < 0.5
                    && (p.local_pos[1] - clear_r.origin.y).abs() < 0.5
                    && (p.size[0] - clear_r.size.x).abs() < 0.5
            })
            .expect("edit clear surface primitive");
        assert_eq!(
            clear_surface.fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );

        assert!(state.handle_click(&desc, clear_r.center()));
        assert!(state.editing);
        assert!(state.edit_core.text().is_empty());
        assert!(state.edit_buffer.is_empty());
        assert_eq!(state.drain_events(), vec![AddressBarEvent::EditCleared]);

        assert_eq!(
            state.hit_test(&desc, clear_r.center()),
            Some(AddressBarHitKind::EditTrigger)
        );
        let out_empty = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        assert!(!out_empty.sub_hits.iter().any(|h| h.node == clear_sub));
    }

    #[test]
    fn history_dropdown_toggle_keyboard_navigation_and_click_selection() {
        let history = vec![
            "C:/Users/Alice".to_owned(),
            "D:/Projects".to_owned(),
            "E:/Archives".to_owned(),
        ];
        let desc = sample_desc().with_history_paths(history.clone());
        let layout = compute_layout(&desc);
        assert!(
            layout.history_dropdown_rect.is_none(),
            "address bar must not show a permanent trailing history dropdown arrow"
        );

        let mut state = AddressBarState::new();
        assert!(state.open_history_dropdown(&desc));
        assert!(state.dropdown_open);
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::HistoryDropdownToggled(true)]
        );

        let dd = layout
            .compute_dropdown_layout(&desc, state.editing, state.dropdown_open)
            .expect("dropdown layout");
        assert_eq!(dd.mode, AddressBarDropdownMode::History);
        assert_eq!(dd.item_rects.len(), 3);
        assert!(dd.popup_rect.origin.y > layout.address_rect.max().y);

        let out = emit_address_bar(1, &desc, &state, ControlState::default(), &[]);
        assert_eq!(
            out.overlays.len(),
            1,
            "open dropdown must emit via OverlaySurface"
        );
        let ov = &out.overlays[0];
        assert!(
            ov.surface_chrome.is_some(),
            "open dropdown must emit Overlay SurfaceChrome"
        );
        let mut collector = crate::SceneCollector::new(0);
        collector.push(1, out.clone());
        assert_eq!(collector.backdrops.len(), 1);
        for idx in 0..3 {
            let item_sub = address_bar_sub_node(1, AddressBarHitKind::DropdownItem(idx));
            assert!(
                ov.hits.iter().any(|h| h.node == item_sub),
                "dropdown item {idx} must register overlay HitRegion"
            );
        }

        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert_eq!(state.dropdown_highlighted, Some(0));
        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert_eq!(state.dropdown_highlighted, Some(1));
        assert!(state.handle_key(&desc, KeyChord::named("ArrowUp")));
        assert_eq!(state.dropdown_highlighted, Some(0));
        assert!(state.handle_key(&desc, KeyChord::named("ArrowUp")));
        assert_eq!(state.dropdown_highlighted, Some(2));
        assert!(state.handle_key(&desc, KeyChord::named("Enter")));
        assert!(!state.dropdown_open);
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::HistorySelected {
                index: 2,
                path: "E:/Archives".to_owned(),
            }]
        );

        assert!(
            state
                .handle_command(
                    &desc,
                    &unbound_input::CommandId::new(
                        unbound_input::commands::builtin_commands::ADDRESS_BAR_FOCUS
                    ),
                )
                .handled
        );
        assert!(state.editing);
        assert!(state.dropdown_open);
        let edit_dd = layout
            .compute_dropdown_layout(&desc, state.editing, state.dropdown_open)
            .expect("edit dropdown layout");
        assert_eq!(
            state.hit_test(&desc, edit_dd.item_rects[1].center()),
            Some(AddressBarHitKind::DropdownItem(1))
        );
        assert!(state.handle_click(&desc, edit_dd.item_rects[1].center()));
        assert!(!state.editing);
        assert!(!state.dropdown_open);
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::HistorySelected {
                index: 1,
                path: "D:/Projects".to_owned(),
            }]
        );

        assert!(state.open_history_dropdown(&desc));
        let _ = state.drain_events();
        assert!(state.handle_key(&desc, KeyChord::named("Escape")));
        assert!(!state.dropdown_open);
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::HistoryDropdownToggled(false)]
        );
    }

    #[test]
    fn completion_suggestions_inline_suffix_and_tab_accept() {
        let desc = sample_desc()
            .with_history_paths(vec!["C:/Users/Alice".to_owned()])
            .with_completion_suggestions(vec![
                "C:/Workspace/Assets/Shaders".to_owned(),
                "C:/Workspace/Assets/Scripts".to_owned(),
            ]);

        assert_eq!(
            desc.inline_completion_suffix("C:/Workspace/Assets/S"),
            Some("haders")
        );
        assert_eq!(
            desc.inline_completion_suffix("c:/workspace/assets/s"),
            Some("haders")
        );
        assert_eq!(desc.inline_completion_suffix("D:/Other"), None);

        let mut state = AddressBarState::new();
        state.begin_edit("C:/Workspace/Assets/S");
        assert_eq!(
            desc.active_dropdown_items(state.editing).map(|(m, _)| m),
            Some(AddressBarDropdownMode::Completion)
        );

        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert_eq!(state.dropdown_highlighted, Some(1));
        assert!(state.handle_key(&desc, KeyChord::named("Tab")));
        assert!(state.editing);
        assert_eq!(state.edit_core.text(), "C:/Workspace/Assets/Scripts");
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::CompletionAccepted(
                "C:/Workspace/Assets/Scripts".to_owned()
            )]
        );

        let layout = compute_layout(&desc);
        let dd = layout
            .compute_dropdown_layout(&desc, state.editing, state.dropdown_open)
            .expect("completion dropdown");
        assert_eq!(dd.mode, AddressBarDropdownMode::Completion);
        assert!(state.handle_click(&desc, dd.item_rects[0].center()));
        assert_eq!(state.edit_core.text(), "C:/Workspace/Assets/Shaders");
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::CompletionAccepted(
                "C:/Workspace/Assets/Shaders".to_owned()
            )]
        );

        let hint_desc = sample_desc().with_completion_hint("D:/Work/Notes");
        let mut hint_state = AddressBarState::new();
        hint_state.begin_edit("D:/Work/");
        assert!(hint_state.handle_key(&hint_desc, KeyChord::named("Tab")));
        assert_eq!(hint_state.edit_core.text(), "D:/Work/Notes");
        assert_eq!(
            hint_state.drain_events(),
            vec![AddressBarEvent::CompletionAccepted(
                "D:/Work/Notes".to_owned()
            )]
        );

        let empty_desc = sample_desc();
        let mut empty_state = AddressBarState::new();
        empty_state.begin_edit("C:/");
        assert!(!empty_state.handle_key(&empty_desc, KeyChord::named("Tab")));
        assert!(empty_state.drain_events().is_empty());
    }

    #[test]
    fn fluent_address_bar_metrics_match_win11_scale() {
        assert!((34.0..=36.0).contains(&ADDRESS_BAR_HEIGHT));
        assert!((ADDRESS_BAR_FONT_SIZE - 14.0).abs() < f32::EPSILON);
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        assert!((layout.address_rect.size.y - ADDRESS_BAR_HEIGHT).abs() < f32::EPSILON);
    }

    #[test]
    fn win11_explorer_address_bar_metrics_and_no_overlap_at_960_and_1600() {
        assert!((32.0..=36.0).contains(&ADDRESS_BAR_HEIGHT));
        for width in [960.0_f32, 1600.0_f32] {
            let desc = AddressBarDesc::with_path_segments(
                Rect::new(0.0, 0.0, width, ADDRESS_BAR_HEIGHT),
                "C:/Workspace/Assets/Shaders",
                vec![
                    PathSegment::new("C:", "C:").with_icon(FluentIcon::Folder),
                    PathSegment::new("Workspace", "C:/Workspace"),
                    PathSegment::new("Assets", "C:/Workspace/Assets"),
                    PathSegment::new("Shaders", "C:/Workspace/Assets/Shaders")
                        .with_subfolders(false),
                ],
            )
            .with_nav_buttons(true)
            .with_refresh(true)
            .with_history_paths(vec!["C:/Users/Alice".to_owned()])
            .with_search("Search Shaders");

            let layout = compute_layout(&desc);
            assert!(
                layout.history_dropdown_rect.is_none(),
                "address bar must not render a permanent trailing dropdown arrow at width={width}"
            );

            let nav_rects = [
                layout.back_rect.expect("back_rect"),
                layout.forward_rect.expect("forward_rect"),
                layout.up_rect.expect("up_rect"),
                layout.refresh_rect.expect("refresh_rect"),
            ];
            for nr in nav_rects {
                assert!((32.0..=34.0).contains(&nr.width()));
                assert!((nr.height() - 32.0).abs() < f32::EPSILON);
            }
            for pair in nav_rects.windows(2) {
                let net_gap = pair[1].origin.x - pair[0].max().x;
                let center_dist = pair[1].center().x - pair[0].center().x;
                assert!(
                    (4.0..=6.0).contains(&net_gap),
                    "nav button net gap {net_gap} out of 4..=6 at width={width}"
                );
                assert!(
                    center_dist >= 38.0,
                    "nav button center distance {center_dist} < 38 at width={width}"
                );
            }

            let nav_to_addr_gap = layout.address_rect.origin.x - nav_rects[3].max().x;
            assert!(
                (8.0..=12.0).contains(&nav_to_addr_gap),
                "nav-to-address gap {nav_to_addr_gap} out of 8..=12 at width={width}"
            );

            let sr = layout.search_rect.expect("search_rect");
            assert!(!layout.search_collapsed);
            assert!(
                (240.0..=300.0).contains(&sr.width()),
                "search_rect width {} out of 240..=300 at width={width}",
                sr.width()
            );
            let addr_to_search_gap = sr.origin.x - layout.address_rect.max().x;
            assert!(
                (addr_to_search_gap - 8.0).abs() < 1e-3,
                "address-to-search gap {addr_to_search_gap} != 8.0 at width={width}"
            );
            assert!(sr.max().x <= width + 1e-3);
            let search_text = layout.search_text_rect(false).expect("search_text_rect");
            assert!(search_text.origin.x >= sr.origin.x);
            assert!(search_text.max().x <= sr.max().x);
        }
    }

    #[test]
    fn breadcrumb_dropdown_opens_navigates_scrolls_and_owns_sub_nodes() {
        let mut items = Vec::new();
        for idx in 0..14 {
            items.push(
                BreadcrumbDropdownItem::new(
                    format!("Folder {idx}"),
                    format!("C:/Work/Folder{idx}"),
                )
                .with_current(idx == 1),
            );
        }
        let desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 640.0, ADDRESS_BAR_HEIGHT),
            "C:/Work/Folder1",
            vec![
                PathSegment::new("This PC", "virtual://this-pc").with_subfolders(true),
                PathSegment::new("Local Disk (C:)", "C:/").with_subfolders(true),
                PathSegment::new("Work", "C:/Work").with_subfolders(true),
                PathSegment::new("Folder 1", "C:/Work/Folder1").with_subfolders(true),
            ],
        )
        .with_breadcrumb_dropdown_items(items)
        .with_viewport(Rect::new(0.0, 0.0, 640.0, 320.0));
        let layout = compute_layout(&desc);
        let mut state = AddressBarState::new();

        let last_chev = layout
            .segments
            .last()
            .and_then(|s| s.chevron_rect)
            .expect("last segment chevron");
        assert!(state.handle_click(&desc, last_chev.center()));
        assert_eq!(
            state.breadcrumb_dropdown_anchor,
            Some(BreadcrumbDropdownAnchor::Segment(3))
        );
        let _ = state.drain_events();

        let bdd = layout
            .compute_breadcrumb_dropdown_layout(
                &desc,
                state.breadcrumb_dropdown_anchor,
                state.breadcrumb_dropdown_scroll,
                state.editing,
            )
            .expect("breadcrumb dropdown layout");
        assert!(bdd.visible_items.len() < 14);
        assert!(bdd.popup_rect.max().y <= 320.0 - crate::overlay::TOOLTIP_VIEWPORT_MARGIN + 1e-3);
        assert!(state.handle_wheel(&desc, bdd.popup_rect.center(), -1.0));
        assert_eq!(state.breadcrumb_dropdown_scroll, 1);

        let item_sub = address_bar_sub_node(99, AddressBarHitKind::BreadcrumbDropdownItem(2));
        assert!(address_bar_owns_node(99, item_sub, &desc, &state));

        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert_eq!(state.breadcrumb_dropdown_highlighted, Some(0));
        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert_eq!(state.breadcrumb_dropdown_highlighted, Some(1));
        assert!(state.handle_key(&desc, KeyChord::named("Enter")));
        assert_eq!(state.breadcrumb_dropdown_anchor, None);
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::BreadcrumbDropdownItemSelected {
                anchor: BreadcrumbDropdownAnchor::Segment(3),
                index: 1,
                path: "C:/Work/Folder1".to_owned(),
            }]
        );
    }

    #[test]
    fn breadcrumb_dropdown_toggles_closed_on_repeat_chevron_click_and_handles_empty_state() {
        let desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 560.0, ADDRESS_BAR_HEIGHT),
            "C:/Empty",
            vec![PathSegment::new("Empty", "C:/Empty").with_subfolders(true)],
        )
        .with_breadcrumb_dropdown_empty_label("No subfolders");
        let layout = compute_layout(&desc);
        let mut state = AddressBarState::new();
        let rc = layout.root_chevron_rect.expect("root chevron");

        assert!(state.handle_click(&desc, rc.center()));
        assert_eq!(
            state.breadcrumb_dropdown_anchor,
            Some(BreadcrumbDropdownAnchor::Root)
        );
        assert_eq!(state.drain_events().len(), 1);
        let bdd = layout
            .compute_breadcrumb_dropdown_layout(
                &desc,
                state.breadcrumb_dropdown_anchor,
                state.breadcrumb_dropdown_scroll,
                state.editing,
            )
            .expect("empty breadcrumb dropdown layout");
        assert!(bdd.visible_items.is_empty());
        assert!(bdd.empty_rect.is_some());

        assert!(state.handle_click(&desc, rc.center()));
        assert_eq!(state.breadcrumb_dropdown_anchor, None);
        assert!(state.drain_events().is_empty());
    }

    #[test]
    fn search_box_migration_ghost_completion_highlight_and_query_seq_guard() {
        let desc = sample_desc()
            .with_path_source(SearchSource::External { loading: false })
            .with_completion_suggestions(vec![
                "C:/Workspace/Assets/Shaders".to_owned(),
                "C:/Workspace/Assets/Scripts".to_owned(),
            ]);
        let layout = compute_layout(&desc);
        let path_sb = desc.path_search_desc(&layout);
        assert_eq!(path_sb.mode, SearchBoxMode::DropdownSuggest);
        assert_eq!(path_sb.completion, CompletionMode::InlineGhost);

        let inline_sb = desc
            .inline_search_desc(&layout)
            .expect("inline search desc");
        assert_eq!(inline_sb.mode, SearchBoxMode::InlineFilter);
        assert_eq!(inline_sb.completion, CompletionMode::None);

        let mut state = AddressBarState::new();
        state.begin_edit("C:/Workspace/Assets/S");
        let seq1 = state.query_seq();
        assert!(seq1 >= 1);

        let (mode, resolved) = state.resolve_dropdown_items(&desc);
        assert_eq!(mode, Some(AddressBarDropdownMode::Completion));
        assert_eq!(resolved.len(), 2);
        assert!(!resolved[0].title_char_ranges.is_empty());
        let rich = build_dropdown_row_rich_text(
            Rect::new(0.0, 0.0, 300.0, 32.0),
            &resolved[0],
            ADDRESS_BAR_FONT_SIZE,
            2,
        );
        assert_eq!(rich.text, "C:/Workspace/Assets/Shaders");
        assert_eq!(state.inline_ghost_suffix(&desc).as_deref(), Some("haders"));

        assert!(state.handle_key(&desc, KeyChord::named("ArrowRight")));
        assert_eq!(state.edit_core.text(), "C:/Workspace/Assets/Shaders");
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::CompletionAccepted(
                "C:/Workspace/Assets/Shaders".to_owned()
            )]
        );

        let seq_latest = state.query_seq();
        assert!(!state.apply_async_completions(seq_latest - 1, vec!["C:/Stale".to_owned()]));
        assert!(state.apply_async_completions(seq_latest, vec!["C:/Fresh/Path".to_owned()]));
        assert!(!state.user_selected_suggestion);
    }

    #[test]
    fn smart_enter_q9_and_outside_click_one_step_exit() {
        let desc = sample_desc().with_completion_suggestions(vec![
            "C:/Workspace/Assets/Shaders".to_owned(),
            "C:/Workspace/Assets/Scripts".to_owned(),
        ]);
        let mut state = AddressBarState::new();

        state.begin_edit("C:/Workspace/Assets/S");
        assert!(!state.user_selected_suggestion);
        assert!(state.handle_key(&desc, KeyChord::named("Enter")));
        assert!(!state.editing);
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::PathSubmitted(
                "C:/Workspace/Assets/S".to_owned()
            )]
        );

        state.begin_edit("C:/Workspace/Assets/S");
        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert!(state.user_selected_suggestion);
        let _ = state.handle_text_event(&desc, &TextInputEvent::Insert("h".to_owned()));
        assert!(!state.user_selected_suggestion);
        assert!(state.handle_key(&desc, KeyChord::named("Enter")));
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::PathSubmitted(
                "C:/Workspace/Assets/Sh".to_owned()
            )]
        );

        state.begin_edit("C:/Workspace/Assets/S");
        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert!(state.user_selected_suggestion);
        assert!(state.handle_key(&desc, KeyChord::named("Enter")));
        assert!(!state.editing);
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::PathSubmitted(
                "C:/Workspace/Assets/Scripts".to_owned()
            )]
        );

        state.begin_edit("C:/Workspace");
        assert!(state.editing && state.dropdown_open);
        assert!(state.handle_click(&desc, Vec2::new(950.0, 400.0)));
        assert!(!state.editing);
        assert!(!state.dropdown_open);
        assert!(!state.user_selected_suggestion);
        assert_eq!(state.drain_events(), vec![AddressBarEvent::EditCancelled]);
    }

    #[test]
    fn mru_history_single_delete_button_and_shift_delete_emit_event() {
        let history = vec![
            "C:/Users/Alice".to_owned(),
            "D:/Projects".to_owned(),
            "E:/Archives".to_owned(),
        ];
        let desc = sample_desc().with_history_paths(history);
        let layout = compute_layout(&desc);
        let mut state = AddressBarState::new();

        assert!(state.open_history_dropdown(&desc));
        let _ = state.drain_events();
        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
        assert_eq!(state.dropdown_highlighted, Some(1));
        assert!(
            state
                .handle_command(
                    &desc,
                    &unbound_input::CommandId::new(
                        unbound_input::commands::builtin_commands::ADDRESS_BAR_DELETE_HISTORY
                    ),
                )
                .handled
        );
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::HistoryDeleted {
                index: 1,
                path: "D:/Projects".to_owned(),
            }]
        );
        assert_eq!(state.history_entries().len(), 2);

        let dd = layout
            .compute_dropdown_layout_for_count(
                &desc,
                AddressBarDropdownMode::History,
                state.history_entries().len(),
                state.dropdown_open,
            )
            .expect("dropdown layout");
        let del_r = dropdown_history_delete_rect(dd.item_rects[0]);
        assert_eq!(
            state.hit_test(&desc, del_r.center()),
            Some(AddressBarHitKind::DropdownHistoryDelete(0))
        );
        assert!(state.handle_click(&desc, del_r.center()));
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::HistoryDeleted {
                index: 0,
                path: "C:/Users/Alice".to_owned(),
            }]
        );
        assert_eq!(state.history_entries().len(), 1);
        assert_eq!(state.history_entries()[0].query, "E:/Archives");
    }

    #[test]
    fn address_bar_outside_dismiss_closes_edit_dropdown_and_nested_shortcut_popover() {
        use crate::input_dropdown::{InputDropdownFooter, InputDropdownShortcutItem};

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let footer = InputDropdownFooter::new()
            .with_caption("Path history")
            .with_shortcuts(vec![
                InputDropdownShortcutItem::new("Focus address", "Ctrl+L"),
                InputDropdownShortcutItem::new("Confirm", "Enter"),
            ]);
        let mut desc = sample_desc()
            .with_history_paths(vec!["/home/user/docs".to_owned(), "/tmp".to_owned()])
            .with_dropdown_footer(footer);
        desc.viewport = Some(viewport);

        let mut state = AddressBarState::new();
        state.begin_edit("/home/user/docs");
        assert!(state.editing);
        assert!(state.dropdown_open);

        let _ = state.update_dropdown_hover(&desc, Vec2::new(0.0, 0.0), 1000);
        let kb_center = state.dropdown_footer_keyboard_rect.center();
        assert!(!state.dropdown_footer_keyboard_rect.is_empty());
        assert!(state.update_dropdown_hover(&desc, kb_center, 1010));
        assert!(state.dropdown_shortcut_popover.open);
        assert!(
            state.owns_popup_point(&desc, state.dropdown_shortcut_popover.popover_rect.center())
        );

        let out = emit_address_bar_chrome(88, &desc, &state, ControlState::default());
        assert_eq!(out.overlays.len(), 2);
        assert_eq!(out.overlays[0].nested_level, 0);
        assert_eq!(out.overlays[1].nested_level, 1);

        assert!(state.outside_dismiss(1100));
        assert!(!state.editing);
        assert!(!state.dropdown_open);
        assert!(!state.dropdown_shortcut_popover.open);
    }

    #[test]
    fn path_segment_and_dropdown_item_opacity_badge_and_layout() {
        let seg = PathSegment::new("Archive", "C:/Archive")
            .with_opacity(0.6)
            .with_trailing_icon(Some((FluentIcon::Lock, Some(Token::ACCENT))));
        assert!((seg.opacity - 0.6).abs() < 0.001);
        assert_eq!(
            seg.trailing_icon,
            Some((FluentIcon::Lock, Some(Token::ACCENT)))
        );

        let item = BreadcrumbDropdownItem::new("Docs", "C:/Docs")
            .with_widget_icon(WidgetIcon::fluent(FluentIcon::Folder))
            .with_opacity(0.5)
            .with_icon_badge(Some((FluentIcon::Lock, Some(Token::ACCENT))))
            .with_trailing_icon(Some((FluentIcon::Pin, None)));
        assert!((item.opacity - 0.5).abs() < 0.001);

        let row_rect = Rect::new(0.0, 0.0, 240.0, 30.0);
        let no_icon_layout = compute_dropdown_row_content_layout(row_rect, false, false, false);
        assert_eq!(no_icon_layout.icon_rect, None);
        assert!((no_icon_layout.text_rect.origin.x - 8.0).abs() < 0.001);

        let with_icon_layout = compute_dropdown_row_content_layout(row_rect, true, true, false);
        let icon_r = with_icon_layout.icon_rect.expect("icon rect");
        let trailing_r = with_icon_layout.trailing_icon_rect.expect("trailing rect");
        assert!(with_icon_layout.text_rect.origin.x > icon_r.max().x);
        assert!(with_icon_layout.text_rect.max().x < trailing_r.origin.x);

        let desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 640.0, ADDRESS_BAR_HEIGHT),
            "C:/Archive",
            vec![seg],
        )
        .with_breadcrumb_dropdown_items(vec![item.clone()])
        .with_completion_items(vec![item.clone()])
        .with_history_items(vec![item]);
        assert_eq!(desc.completion_suggestions, vec!["C:/Docs".to_owned()]);
        assert_eq!(desc.history_paths, vec!["C:/Docs".to_owned()]);

        let layout = compute_layout(&desc);
        assert_eq!(layout.segments.len(), 1);
        let seg_layout = layout.segments[0];
        let ti_r = seg_layout
            .trailing_icon_rect
            .expect("segment trailing icon rect");
        assert!(seg_layout.text_rect().max().x <= ti_r.origin.x);

        let state = AddressBarState {
            breadcrumb_dropdown_anchor: Some(BreadcrumbDropdownAnchor::Segment(0)),
            ..AddressBarState::default()
        };
        let out = emit_address_bar_chrome(100, &desc, &state, ControlState::default());
        assert_eq!(out.overlays.len(), 1);
        let bdd_icons = &out.overlays[0].icons;
        assert_eq!(bdd_icons.len(), 3);
        assert!((bdd_icons[0].options.opacity - 0.5).abs() < 0.001);
        assert!((bdd_icons[1].options.opacity - 1.0).abs() < 0.001);
        assert!((bdd_icons[2].options.opacity - 1.0).abs() < 0.001);

        let q = GlyphQuad {
            rect: Rect::new(10.0, 4.0, 8.0, 12.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            msdf: false,
            color: false,
            phase: 0,
        };
        let runs_out = emit_address_bar_text_layer_with_runs(
            &[(&[q], 0.6)],
            &[],
            &TextInputVisual::default(),
            false,
            false,
            false,
            10,
        );
        let glyph = runs_out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Glyph)
            .expect("segment glyph");
        assert!((glyph.opacity() - 0.6).abs() < 0.02);
    }

    #[test]
    fn path_segment_and_dropdown_item_visual_highlights_emit() {
        let seg = PathSegment::new("Archive", "C:/Archive")
            .with_icon_badge(Some((FluentIcon::Lock, Some(Token::ACCENT))))
            .with_border_highlight(Some(Token::PRIMARY))
            .with_tint_fill(Some(Token::ACCENT));
        assert_eq!(
            seg.icon_badge,
            Some((FluentIcon::Lock, Some(Token::ACCENT)))
        );
        assert_eq!(seg.border_highlight, Some(Token::PRIMARY));
        assert_eq!(seg.tint_fill, Some(Token::ACCENT));

        let item = BreadcrumbDropdownItem::new("Docs", "C:/Docs")
            .with_border_highlight(Some(Token::PRIMARY))
            .with_tint_fill(Some(Token::ACCENT));
        assert_eq!(item.border_highlight, Some(Token::PRIMARY));
        assert_eq!(item.tint_fill, Some(Token::ACCENT));

        let desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 640.0, ADDRESS_BAR_HEIGHT),
            "C:/Archive",
            vec![seg],
        )
        .with_breadcrumb_dropdown_items(vec![item]);

        let state = AddressBarState {
            breadcrumb_dropdown_anchor: Some(BreadcrumbDropdownAnchor::Segment(0)),
            ..AddressBarState::default()
        };
        let out = emit_address_bar_chrome(101, &desc, &state, ControlState::default());

        assert!(out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.border_token_or_tex == u32::from(Token::PRIMARY.raw())
        }));
        assert!(out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::ACCENT.raw())
                && (p.opacity() - 0.10).abs() < 0.02
        }));
        assert!(
            out.icons
                .iter()
                .any(|cmd| cmd.options.color == Token::ACCENT)
        );

        let overlay = &out.overlays[0];
        assert!(overlay.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.border_token_or_tex == u32::from(Token::PRIMARY.raw())
        }));
        assert!(overlay.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::ACCENT.raw())
                && (p.opacity() - 0.10).abs() < 0.02
        }));
    }

    #[test]
    fn selection_overlay_uses_fill_not_inner_shadow() {
        let visual = TextInputVisual {
            caret: Rect::new(40.0, 6.0, 1.5, 20.0),
            selection: Some(Rect::new(12.0, 6.0, 48.0, 20.0)),
            preedit: None,
            caret_visible: true,
        };
        let out = emit_address_bar_text_layer(&[], &[], &visual, true, false, false, 10);
        let sel = out
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(Token::SELECTION.raw()))
            .expect("selection overlay primitive");
        let (_, _, flags) = GpuPrimitiveInstance::unpack_type(sel.prim_type_and_flags);
        let sub_elem = (flags & 0b111) as u8;
        assert_eq!(sub_elem, SubElement::Background as u8);
        assert_ne!(sub_elem, SubElement::InnerShadow as u8);
        assert_eq!(sel.opacity(), 1.0);
    }

    #[test]
    fn inline_search_box_remains_clickable_after_outside_dismiss() {
        let desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 720.0, ADDRESS_BAR_HEIGHT),
            "C:/Workspace",
            vec![PathSegment::new("Workspace", "C:/Workspace")],
        )
        .with_search("搜索");
        let layout = compute_layout(&desc);
        let search_center = layout.search_rect.expect("search rect").center();

        let mut state = AddressBarState::new();
        state.begin_edit("C:/Workspace");
        assert!(state.outside_dismiss(5000));
        assert!(!state.editing);
        assert!(!state.search_focused);

        assert!(state.handle_click(&desc, search_center));
        assert!(state.search_focused);
        assert!(state.inline_search.focused);

        assert!(state.outside_dismiss(5000));
        assert!(!state.search_focused);
        assert!(state.handle_click_at(&desc, search_center, 5500));
        assert!(state.search_focused);
        assert!(state.inline_search.focused);
    }

    #[test]
    fn pointer_down_drag_double_triple_click_select_text_in_edit_and_search_modes() {
        let desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 760.0, ADDRESS_BAR_HEIGHT),
            "alpha beta gamma",
            vec![PathSegment::new("alpha", "alpha")],
        )
        .with_search("搜索");
        let layout = compute_layout(&desc);
        let fixed_measure = |s: &str| s.chars().count() as f32 * 10.0;

        let mut state = AddressBarState::new();
        state.begin_edit("alpha beta gamma");
        let edit_rect = layout.edit_text_rect(true);
        let edit_y = edit_rect.center().y;

        assert!(state.handle_pointer_down_with_measure(
            &desc,
            Vec2::new(edit_rect.origin.x + 20.0, edit_y),
            1,
            false,
            100,
            fixed_measure,
        ));
        assert!(state.is_pointer_dragging_text());
        assert_eq!(state.edit_core.cursor(), 2);
        assert_eq!(state.edit_core.selected_text(), None);

        assert!(state.handle_pointer_drag_with_measure(
            &desc,
            Vec2::new(edit_rect.origin.x + 50.0, edit_y),
            fixed_measure,
        ));
        assert_eq!(state.edit_core.selected_text(), Some("pha"));
        assert!(state.handle_pointer_up());
        assert!(!state.is_pointer_dragging_text());

        assert!(state.handle_pointer_down_with_measure(
            &desc,
            Vec2::new(edit_rect.origin.x + 100.0, edit_y),
            1,
            true,
            120,
            fixed_measure,
        ));
        assert_eq!(state.edit_core.selected_text(), Some("pha beta"));

        assert!(state.handle_pointer_down_with_measure(
            &desc,
            Vec2::new(edit_rect.origin.x + 75.0, edit_y),
            2,
            false,
            140,
            fixed_measure,
        ));
        assert_eq!(state.edit_core.selected_text(), Some("beta"));

        assert!(state.handle_pointer_down_with_measure(
            &desc,
            Vec2::new(edit_rect.origin.x + 75.0, edit_y),
            3,
            false,
            160,
            fixed_measure,
        ));
        assert_eq!(state.edit_core.selected_text(), Some("alpha beta gamma"));

        let search_center = layout.search_rect.expect("search rect").center();
        assert!(state.handle_click_at(&desc, search_center, 200));
        assert!(state.search_focused);
        let _ = state.handle_text_event(&desc, &TextInputEvent::Insert("foo bar baz".to_owned()));
        let search_text_rect = layout.search_text_rect(true).expect("search text rect");
        let search_y = search_text_rect.center().y;

        assert!(state.handle_pointer_down_with_measure(
            &desc,
            Vec2::new(search_text_rect.origin.x + 10.0, search_y),
            1,
            false,
            220,
            fixed_measure,
        ));
        assert!(state.is_pointer_dragging_text());
        assert_eq!(state.search_core.cursor(), 1);

        assert!(state.handle_pointer_drag_with_measure(
            &desc,
            Vec2::new(search_text_rect.origin.x + 70.0, search_y),
            fixed_measure,
        ));
        assert_eq!(state.search_core.selected_text(), Some("oo bar"));
        assert!(state.handle_pointer_up());
        assert!(!state.is_pointer_dragging_text());

        assert!(state.handle_pointer_down_with_measure(
            &desc,
            Vec2::new(search_text_rect.origin.x + 110.0, search_y),
            1,
            true,
            240,
            fixed_measure,
        ));
        assert_eq!(state.search_core.selected_text(), Some("oo bar baz"));

        assert!(state.handle_pointer_down_with_measure(
            &desc,
            Vec2::new(search_text_rect.origin.x + 55.0, search_y),
            2,
            false,
            260,
            fixed_measure,
        ));
        assert_eq!(state.search_core.selected_text(), Some("bar"));

        assert!(state.handle_pointer_down_with_measure(
            &desc,
            Vec2::new(search_text_rect.origin.x + 55.0, search_y),
            3,
            false,
            280,
            fixed_measure,
        ));
        assert_eq!(state.search_core.selected_text(), Some("foo bar baz"));
    }

    #[test]
    fn handle_key_with_outcome_preserves_clipboard_payloads_and_select_all() {
        let desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 720.0, ADDRESS_BAR_HEIGHT),
            "C:/Docs/Report",
            vec![PathSegment::new("Docs", "C:/Docs")],
        )
        .with_search("搜索");

        let mut state = AddressBarState::new();
        state.begin_edit("C:/Docs/Report");

        let cmd_select_all = unbound_input::CommandId::new(
            unbound_input::commands::builtin_commands::TEXT_SELECT_ALL,
        );
        let cmd_copy =
            unbound_input::CommandId::new(unbound_input::commands::builtin_commands::TEXT_COPY);
        let cmd_cut =
            unbound_input::CommandId::new(unbound_input::commands::builtin_commands::TEXT_CUT);
        let cmd_paste =
            unbound_input::CommandId::new(unbound_input::commands::builtin_commands::TEXT_PASTE);

        let out_a = state.handle_command(&desc, &cmd_select_all);
        assert!(out_a.handled);
        assert_eq!(state.edit_core.selected_text(), Some("C:/Docs/Report"));

        let out_c = state.handle_command(&desc, &cmd_copy);
        assert!(out_c.handled);
        assert_eq!(out_c.copied.as_deref(), Some("C:/Docs/Report"));
        assert_eq!(out_c.cut, None);
        assert!(!out_c.paste_requested);

        let out_v = state.handle_command(&desc, &cmd_paste);
        assert!(out_v.handled);
        assert!(out_v.paste_requested);
        assert_eq!(out_v.copied, None);
        assert_eq!(out_v.cut, None);

        let out_x = state.handle_command(&desc, &cmd_cut);
        assert!(out_x.handled);
        assert_eq!(out_x.cut.as_deref(), Some("C:/Docs/Report"));
        assert_eq!(state.current_edit_text(), "");

        let layout = compute_layout(&desc);
        let search_center = layout.search_rect.expect("search rect").center();
        assert!(state.handle_click_at(&desc, search_center, 300));
        let _ = state.handle_text_event(&desc, &TextInputEvent::Insert("hello".to_owned()));

        assert!(state.handle_command(&desc, &cmd_select_all).handled);
        let search_c = state.handle_command(&desc, &cmd_copy);
        assert!(search_c.handled);
        assert_eq!(search_c.copied.as_deref(), Some("hello"));

        let search_v = state.handle_command(&desc, &cmd_paste);
        assert!(search_v.handled);
        assert!(search_v.paste_requested);

        let search_x = state.handle_command(&desc, &cmd_cut);
        assert!(search_x.handled);
        assert_eq!(search_x.cut.as_deref(), Some("hello"));
        assert_eq!(state.search_core.text(), "");
    }

    #[test]
    fn breadcrumb_dropdown_filter_emits_primary_soft_capsule_elides_long_label_and_preserves_trailing_space()
     {
        let mut desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 560.0, ADDRESS_BAR_HEIGHT),
            "/Root",
            vec![PathSegment::new("Root", "/Root")],
        )
        .with_breadcrumb_dropdown_items(vec![
            BreadcrumbDropdownItem::new("Alpha Beta", "/Root/Alpha Beta"),
            BreadcrumbDropdownItem::new(
                "Alpha_VeryLongDirectoryName_ThatMustBeElidedInsidePopupBounds",
                "/Root/Long",
            ),
        ]);
        desc.viewport = Some(Rect::new(0.0, 0.0, 800.0, 600.0));

        let mut state = AddressBarState::new();
        state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);
        let _ = state.handle_text_event(&desc, &TextInputEvent::Insert("Beta".to_owned()));

        let fixed_shaper = |text: &str, origin: Vec2, size: f32| -> Vec<GlyphQuad> {
            let mut quads = Vec::new();
            let mut x = origin.x;
            for ch in text.chars() {
                if !ch.is_whitespace() {
                    quads.push(GlyphQuad {
                        rect: Rect::new(x, origin.y, 8.0, size),
                        uv: [0.0, 0.0, 1.0, 1.0],
                        layer: 0,
                        color: false,
                        msdf: false,
                        phase: 0,
                    });
                }
                x += 8.0;
            }
            quads
        };

        let out = emit_address_bar_chrome_with_shaper(
            0xAB01,
            &desc,
            &state,
            ControlState::default(),
            fixed_shaper,
        );
        let overlay = out
            .overlays
            .iter()
            .find(|ov| ov.key == address_bar_breadcrumb_dropdown_overlay_key(0xAB01))
            .expect("breadcrumb dropdown overlay");

        let primary_soft_capsules: Vec<_> = overlay
            .primitives
            .iter()
            .filter(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY_SOFT.raw()))
            .collect();
        assert!(
            !primary_soft_capsules.is_empty(),
            "filtered breadcrumb row must emit PRIMARY_SOFT highlight capsule"
        );
        let layout = compute_layout(&desc);
        let bdd = layout
            .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
            .expect("breadcrumb dropdown layout");
        let row_layout =
            compute_dropdown_row_content_layout(bdd.visible_items[0].1, false, false, false);
        let beta_capsule_x = primary_soft_capsules[0].local_pos[0];
        assert!(
            beta_capsule_x > row_layout.text_rect.origin.x + 40.0,
            "trailing whitespace in preceding span must advance cursor_x before highlighted span"
        );

        let mut long_state = AddressBarState::new();
        long_state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);
        let _ = long_state.handle_text_event(&desc, &TextInputEvent::Insert("Alpha".to_owned()));
        let long_out = emit_address_bar_chrome_with_shaper(
            0xAB02,
            &desc,
            &long_state,
            ControlState::default(),
            fixed_shaper,
        );
        let long_overlay = long_out
            .overlays
            .iter()
            .find(|ov| ov.key == address_bar_breadcrumb_dropdown_overlay_key(0xAB02))
            .expect("long label overlay");
        let long_bdd = layout
            .compute_breadcrumb_dropdown_layout_for_state(&desc, &long_state)
            .expect("long bdd layout");
        for prim in &long_overlay.primitives {
            assert!(
                prim.local_pos[0] + prim.size[0] <= long_bdd.popup_rect.max().x + 0.5,
                "filtered breadcrumb primitives must not overflow popup_rect right edge"
            );
        }
    }

    #[test]
    fn breadcrumb_dropdown_search_box_emits_caret_selection_and_ime_preedit_underline() {
        let mut desc = AddressBarDesc::with_path_segments(
            Rect::new(0.0, 0.0, 560.0, ADDRESS_BAR_HEIGHT),
            "/Root",
            vec![PathSegment::new("Root", "/Root")],
        )
        .with_breadcrumb_dropdown_items(vec![BreadcrumbDropdownItem::new("Docs", "/Root/Docs")]);
        desc.viewport = Some(Rect::new(0.0, 0.0, 800.0, 600.0));

        let fixed_shaper = |text: &str, origin: Vec2, size: f32| -> Vec<GlyphQuad> {
            text.chars()
                .enumerate()
                .map(|(i, _)| GlyphQuad {
                    rect: Rect::new(origin.x + i as f32 * 8.0, origin.y, 8.0, size),
                    uv: [0.0, 0.0, 1.0, 1.0],
                    layer: 0,
                    color: false,
                    msdf: false,
                    phase: 0,
                })
                .collect()
        };

        let mut sel_state = AddressBarState::new();
        sel_state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);
        let _ = sel_state.handle_text_event(&desc, &TextInputEvent::Insert("Doc".to_owned()));
        let _ = sel_state.handle_text_event(&desc, &TextInputEvent::SelectAll);
        let sel_out = emit_address_bar_chrome_with_shaper(
            0xAB03,
            &desc,
            &sel_state,
            ControlState::default(),
            fixed_shaper,
        );
        let sel_overlay = sel_out
            .overlays
            .iter()
            .find(|ov| ov.key == address_bar_breadcrumb_dropdown_overlay_key(0xAB03))
            .expect("selection overlay");
        let has_visible_selection = sel_overlay.primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::SELECTION.raw())
                && p.opacity() > 0.5
                && p.size[0] > 1.0
        });
        assert!(
            has_visible_selection,
            "breadcrumb search box must emit visible selection rect"
        );

        let mut ime_state = AddressBarState::new();
        ime_state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);
        let _ = ime_state.handle_text_event(
            &desc,
            &TextInputEvent::ImePreedit {
                text: "wen".to_owned(),
                cursor: Some(3),
            },
        );
        let ime_out = emit_address_bar_chrome_with_shaper(
            0xAB04,
            &desc,
            &ime_state,
            ControlState::default(),
            fixed_shaper,
        );
        let ime_overlay = ime_out
            .overlays
            .iter()
            .find(|ov| ov.key == address_bar_breadcrumb_dropdown_overlay_key(0xAB04))
            .expect("ime overlay");
        let has_visible_preedit = ime_overlay.primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::PREEDIT_UNDERLINE.raw())
                && p.opacity() > 0.5
                && p.size[0] > 1.0
        });
        let has_visible_caret = ime_overlay.primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::TEXT_PRIMARY.raw())
                && p.opacity() > 0.5
                && (p.size[0] - 1.5).abs() < 0.05
        });
        assert!(
            has_visible_preedit,
            "breadcrumb search box must emit visible IME preedit underline"
        );
        assert!(
            has_visible_caret,
            "breadcrumb search box must emit visible caret"
        );
    }

    #[test]
    fn address_bar_three_dropdown_snapshots_use_stable_keys_epochs_and_real_geometry() {
        let mut desc = AddressBarDesc::new(
            Rect::new(20.0, 20.0, 480.0, 34.0),
            vec!["Workspace".to_owned(), "Crates".to_owned()],
        )
        .with_viewport(Rect::new(0.0, 0.0, 800.0, 600.0))
        .with_breadcrumb_dropdown_items(vec![
            BreadcrumbDropdownItem::new("Alpha", "/workspace/crates/alpha"),
            BreadcrumbDropdownItem::new("Beta", "/workspace/crates/beta"),
            BreadcrumbDropdownItem::new("Gamma", "/workspace/crates/gamma"),
        ])
        .with_history_paths(vec![
            "/workspace/crates".to_owned(),
            "/workspace/docs".to_owned(),
        ])
        .with_completion_suggestions(vec![
            "/workspace/crates/alpha".to_owned(),
            "/workspace/crates/beta".to_owned(),
        ]);

        let layout = compute_layout(&desc);

        let mut state = AddressBarState::new();
        assert!(
            layout
                .breadcrumb_dropdown_overlay_transition_snapshot(0xAA01, &desc, &state)
                .is_none()
        );
        state.breadcrumb_dropdown_anchor = Some(BreadcrumbDropdownAnchor::Segment(0));
        let bdd_seg0 = layout
            .breadcrumb_dropdown_overlay_transition_snapshot(0xAA01, &desc, &state)
            .expect("segment 0 breadcrumb snapshot");
        assert_eq!(bdd_seg0.snapshot.items.len(), 3);
        let key_beta_seg0 = bdd_seg0.snapshot.items[1].key;

        state.breadcrumb_dropdown_search_open = true;
        state.breadcrumb_dropdown_search_core = crate::text_input::TextEditState::with_text("beta");
        let bdd_seg0_filtered = layout
            .breadcrumb_dropdown_overlay_transition_snapshot(0xAA01, &desc, &state)
            .expect("filtered segment 0 snapshot");
        assert_eq!(bdd_seg0_filtered.dataset_epoch, bdd_seg0.dataset_epoch);
        assert_eq!(bdd_seg0_filtered.snapshot.items.len(), 1);
        assert_eq!(bdd_seg0_filtered.snapshot.items[0].key, key_beta_seg0);

        state.breadcrumb_dropdown_anchor = Some(BreadcrumbDropdownAnchor::Segment(1));
        state.breadcrumb_dropdown_search_open = false;
        state.breadcrumb_dropdown_search_core = crate::text_input::TextEditState::new();
        let bdd_seg1 = layout
            .breadcrumb_dropdown_overlay_transition_snapshot(0xAA01, &desc, &state)
            .expect("segment 1 breadcrumb snapshot");
        assert_ne!(bdd_seg1.dataset_epoch, bdd_seg0.dataset_epoch);
        assert_ne!(bdd_seg1.snapshot.items[1].key, key_beta_seg0);

        state.breadcrumb_dropdown_anchor = None;
        state.dropdown_open = true;
        state.editing = false;
        let hist_snap = layout
            .dropdown_overlay_transition_snapshot(0xAA01, &desc, &state)
            .expect("history dropdown snapshot");
        assert_eq!(hist_snap.snapshot.items.len(), 2);
        let docs_key = hist_snap.snapshot.items[1].key;

        desc.history_paths = vec!["/workspace/docs/".to_owned()];
        let hist_after_delete = layout
            .dropdown_overlay_transition_snapshot(0xAA01, &desc, &state)
            .expect("history snapshot after delete");
        assert_eq!(hist_after_delete.dataset_epoch, hist_snap.dataset_epoch);
        assert_eq!(hist_after_delete.snapshot.items.len(), 1);
        assert_eq!(hist_after_delete.snapshot.items[0].key, docs_key);

        state.editing = true;
        let comp_snap = layout
            .dropdown_overlay_transition_snapshot(0xAA01, &desc, &state)
            .expect("completion dropdown snapshot");
        assert_ne!(comp_snap.dataset_epoch, hist_snap.dataset_epoch);
        assert_eq!(comp_snap.snapshot.items.len(), 2);
    }

    #[test]
    fn left_focus_underline_turns_off_when_inline_search_focused() {
        let desc = sample_desc();
        let layout = compute_layout(&desc);
        let addr_r = layout.address_rect;
        let find_left_underline_opacity = |state: &AddressBarState, control: ControlState| -> (usize, f32) {
            let out = emit_address_bar(1, &desc, state, control, &[]);
            let count = out.primitives.len();
            let bar = out
                .primitives
                .iter()
                .find(|p| {
                    p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                        && (p.size[1] - 2.0).abs() < 0.01
                        && p.local_pos[0] >= addr_r.origin.x
                        && p.local_pos[0] <= addr_r.max().x
                })
                .expect("left address bar focus underline primitive must always exist");
            (count, bar.opacity())
        };

        let mut search_state = AddressBarState::new();
        search_state.search_focused = true;
        search_state.inline_search.focused = true;
        let focused = ControlState {
            focused: true,
            focus_visible: true,
            ..Default::default()
        };
        let (cnt_search, op_search) = find_left_underline_opacity(&search_state, focused);
        assert_eq!(op_search, 0.0);

        let idle_state = AddressBarState::new();
        let (cnt_addr, op_addr) = find_left_underline_opacity(&idle_state, focused);
        assert_eq!(op_addr, 1.0);
        assert_eq!(cnt_search, cnt_addr);

        let mut edit_state = AddressBarState::new();
        edit_state.begin_edit(&desc.full_path());
        let (cnt_edit, op_edit) = find_left_underline_opacity(&edit_state, ControlState::default());
        assert_eq!(op_edit, 1.0);
        assert_eq!(cnt_edit, cnt_addr);

        let disabled = ControlState {
            disabled: true,
            focused: true,
            ..Default::default()
        };
        let (cnt_dis, op_dis) = find_left_underline_opacity(&edit_state, disabled);
        assert_eq!(op_dis, 0.0);
        assert_eq!(cnt_dis, cnt_addr);
    }

    #[test]
    fn editing_two_stage_escape_closes_dropdown_before_cancelling_edit() {
        let hist_desc = sample_desc().with_history_paths(vec![
            "C:/Workspace".to_owned(),
            "D:/Projects".to_owned(),
        ]);
        let mut state = AddressBarState::new();
        state.begin_edit("C:/Workspace/Custom");
        assert!(state.editing);
        assert!(state.dropdown_open);

        assert!(state.handle_key(&hist_desc, KeyChord::named("Escape")));
        assert!(!state.dropdown_open);
        assert!(state.editing);
        assert_eq!(state.current_edit_text(), "C:/Workspace/Custom");
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::HistoryDropdownToggled(false)]
        );

        assert!(state.handle_key(&hist_desc, KeyChord::named("Escape")));
        assert!(!state.editing);
        assert!(!state.dropdown_open);
        assert_eq!(state.drain_events(), vec![AddressBarEvent::EditCancelled]);

        let comp_desc = sample_desc().with_completion_suggestions(vec![
            "C:/Workspace/Assets/Shaders".to_owned(),
            "C:/Workspace/Assets/Scripts".to_owned(),
        ]);
        state.begin_edit("C:/Workspace/Assets/S");
        assert!(state.editing);
        assert!(state.dropdown_open);

        assert!(state.handle_key(&comp_desc, KeyChord::named("Escape")));
        assert!(!state.dropdown_open);
        assert!(state.editing);
        assert_eq!(state.current_edit_text(), "C:/Workspace/Assets/S");
        assert_eq!(
            state.drain_events(),
            vec![AddressBarEvent::HistoryDropdownToggled(false)]
        );

        assert!(state.handle_key(&comp_desc, KeyChord::named("Escape")));
        assert!(!state.editing);
        assert_eq!(state.drain_events(), vec![AddressBarEvent::EditCancelled]);
    }

    #[test]
    fn cancel_edit_restores_origin_path_from_begin_edit() {
        let desc = sample_desc();
        let mut state = AddressBarState::new();
        state.begin_edit("/Root/Projects/App");
        assert!(state.editing);
        assert_eq!(state.current_edit_text(), "/Root/Projects/App");

        let _ = state.handle_text_event(&desc, &TextInputEvent::Insert("/Draft/Modified".into()));
        assert_eq!(state.current_edit_text(), "/Draft/Modified");

        state.cancel_edit();
        assert!(!state.editing);
        assert_eq!(state.path_search.edit.text(), "/Root/Projects/App");
        assert_eq!(state.edit_core.text(), "/Root/Projects/App");
        assert_eq!(state.edit_buffer, "/Root/Projects/App");
        assert_eq!(state.drain_events(), vec![AddressBarEvent::EditCancelled]);
    }
}
