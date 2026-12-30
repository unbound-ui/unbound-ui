use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::data::{
    BlendMode, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CursorKind, FocusId, FocusNode, FocusScope, HitLayer, HitRegion, ScopeId, TextInputMode,
};
use unbound_math::{Rect, Vec2, f16};
use unbound_text::SpanColor;
use unbound_theme::{CornerRole, TabSizingSettings, TabWidthModePreference, Token};
use unbound_workspace::TabGroupColor;

use crate::icon_renderer::IconDrawCommand;
use crate::overlay::{OverlayMotionKind, ResolvedOverlayMotion};
use crate::primitive::{
    glyphs, glyphs_colored, glyphs_with_opacity, instance, outlined, outset_outline, surface,
};
use crate::shell::{WidgetIcon, icon_badge_rect, push_widget_icon_command_with_opacity};
use crate::shell_chrome_tabs::{
    SHELL_CHROME_ICON_LABEL_GAP, SHELL_CHROME_ICON_LEFT_INSET, SHELL_CHROME_ICON_SIZE,
    SHELL_CHROME_LEFT_INSET, ShellChromeTabTokens, emit_shell_chrome_close_button_primitives,
    emit_shell_chrome_concave_flares, emit_shell_chrome_tab_card_surface,
    emit_shell_chrome_tab_divider, shell_chrome_attached_top_inset, shell_chrome_text_style,
};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use crate::tab_strip_actions::{
    TAB_STRIP_ACTION_DIVIDER_GAP, TAB_STRIP_ACTION_DIVIDER_H, TAB_STRIP_ACTION_DIVIDER_W,
    TabStripActionButtonSpec, emit_tab_strip_action_button, emit_tab_strip_divider,
};
use crate::tabs::{
    TAB_ADD_DROPDOWN_WIDTH, TAB_CLOSE_HIT_SIZE, TAB_MAX_WIDTH, TAB_MIN_WIDTH,
    TAB_SHELL_CORNER_RADIUS,
};
use crate::title_bar::{
    TITLE_BAR_CAPTION_Z, TITLE_BAR_FUSED_HEIGHT, TITLE_BAR_HEIGHT, TITLE_BAR_MIN_DRAG_WIDTH,
};
use crate::{
    AlignX, AlignY, ControlState, OverlaySurface, PointerPhase, TextCtx, UiWidget,
    WidgetInputEvent, WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
};

pub const WORKSPACE_Z_PANE: u16 = 200;

pub const WORKSPACE_Z_FUSED_TAB_STRIP: u16 = 520;

pub const WORKSPACE_Z_DOCKING_OVERLAY: u16 = 620;

pub const WORKSPACE_Z_WINDOW_CONTENT_OVERLAY_OFFSET: u16 =
    unbound_abi::LayerTier::PAGE_CHROME_STRIDE;

pub const WORKSPACE_Z_WINDOW_CONTENT_OVERLAY: u16 =
    unbound_abi::LayerTier::PAGE_CHROME_BASE + WORKSPACE_Z_WINDOW_CONTENT_OVERLAY_OFFSET;

const _: () = {
    assert!(WORKSPACE_Z_WINDOW_CONTENT_OVERLAY > unbound_abi::LayerTier::PAGE_CHROME_BASE);
    assert!(
        WORKSPACE_Z_WINDOW_CONTENT_OVERLAY
            >= unbound_abi::LayerTier::PAGE_CHROME_BASE
                + unbound_abi::LayerTier::PAGE_CHROME_STRIDE
    );
    assert!(WORKSPACE_Z_WINDOW_CONTENT_OVERLAY <= unbound_abi::LayerTier::PAGE_CHROME_MAX);
    assert!(WORKSPACE_Z_WINDOW_CONTENT_OVERLAY < 1000 || WORKSPACE_Z_WINDOW_CONTENT_OVERLAY > 1023);
    assert!(
        WORKSPACE_Z_WINDOW_CONTENT_OVERLAY + 128 <= unbound_abi::LayerTier::IMMERSIVE_STAGE_MAX
    );
};

pub const WORKSPACE_Z_TITLE_BAR_CONTROLS: u16 = TITLE_BAR_CAPTION_Z;

pub const WORKSPACE_Z_MODAL_POPUP: u16 = unbound_abi::LayerTier::TRANSIENT_POPUP_BASE + 6000;

pub const WORKSPACE_TAB_MIN_WIDTH: f32 = TAB_MIN_WIDTH;

pub const WORKSPACE_TAB_MAX_WIDTH: f32 = TAB_MAX_WIDTH;

pub const WORKSPACE_PINNED_TAB_WIDTH: f32 = 56.0;

const WORKSPACE_PINNED_TAB_MAX_WIDTH: f32 = 132.0;

pub const WORKSPACE_PINNED_DIVIDER_GAP: f32 = 9.0;

pub const WORKSPACE_COLOR_GROUP_HEADER_MIN_WIDTH: f32 = 24.0;

pub const WORKSPACE_COLOR_GROUP_HEADER_MAX_WIDTH: f32 = 168.0;

pub const WORKSPACE_COLOR_GROUP_HEADER_GAP: f32 = 4.0;

pub const WORKSPACE_COLOR_GROUP_BAR_HEIGHT: f32 = 2.0;

pub const WORKSPACE_OVERFLOW_BUTTON_WIDTH: f32 = 28.0;

pub const WORKSPACE_OVERFLOW_BUTTON_HEIGHT: f32 = 28.0;

pub const WORKSPACE_TAB_LIST_BUTTON_WIDTH: f32 = 28.0;

pub const WORKSPACE_SCROLL_BUTTON_WIDTH: f32 = 24.0;

pub const WORKSPACE_ADD_BUTTON_WIDTH: f32 = 28.0;

pub const WORKSPACE_ADD_DROPDOWN_WIDTH: f32 = TAB_ADD_DROPDOWN_WIDTH;

pub const WORKSPACE_STRIP_BUTTON_GAP: f32 = 4.0;

pub const DEFAULT_CHROME_EDGE_TRIGGER_DP: f32 = 6.0;

pub const DEFAULT_CHROME_COLLAPSE_DWELL_MS: u64 = 700;

pub const DEFAULT_CHROME_COLLAPSE_FADE_MS: u64 = 500;

pub const DEFAULT_CHROME_SLIDE_IN_MS: u64 = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkspaceZLayer {
    WorkspacePane = 0,
    FusedTabStrip = 1,
    DockingOverlay = 2,
    TitleBarControls = 3,
    WindowContentOverlay = 4,
    ModalPopup = 5,
}

impl WorkspaceZLayer {
    pub const ALL: [Self; 6] = [
        Self::WorkspacePane,
        Self::FusedTabStrip,
        Self::DockingOverlay,
        Self::TitleBarControls,
        Self::WindowContentOverlay,
        Self::ModalPopup,
    ];

    #[must_use]
    pub const fn z_base(self) -> u16 {
        match self {
            Self::WorkspacePane => WORKSPACE_Z_PANE,
            Self::FusedTabStrip => WORKSPACE_Z_FUSED_TAB_STRIP,
            Self::DockingOverlay => WORKSPACE_Z_DOCKING_OVERLAY,
            Self::WindowContentOverlay => WORKSPACE_Z_WINDOW_CONTENT_OVERLAY,
            Self::TitleBarControls => WORKSPACE_Z_TITLE_BAR_CONTROLS,
            Self::ModalPopup => WORKSPACE_Z_MODAL_POPUP,
        }
    }

    #[must_use]
    pub const fn hit_layer(self) -> unbound_input::HitLayer {
        match self {
            Self::ModalPopup => unbound_input::HitLayer::ModalStack,
            Self::WindowContentOverlay => unbound_input::HitLayer::PageChrome,
            _ => unbound_input::HitLayer::Flow,
        }
    }

    #[must_use]
    pub const fn blocks_workspace_interaction(self) -> bool {
        matches!(self, Self::WindowContentOverlay | Self::ModalPopup)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromeCollapseConfig {
    pub edge_trigger_height: f32,
    pub dwell_ms: u64,
    pub fade_out_ms: u64,
    pub slide_in_ms: u64,
}

impl Default for ChromeCollapseConfig {
    fn default() -> Self {
        Self {
            edge_trigger_height: DEFAULT_CHROME_EDGE_TRIGGER_DP,
            dwell_ms: DEFAULT_CHROME_COLLAPSE_DWELL_MS,
            fade_out_ms: DEFAULT_CHROME_COLLAPSE_FADE_MS,
            slide_in_ms: DEFAULT_CHROME_SLIDE_IN_MS,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChromeCollapsePhase {
    #[default]
    Expanded,
    Holding,
    FadingOut,
    Collapsed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChromeCollapseInput {
    pub allow_chrome_collapse: bool,
    pub is_split: bool,
    pub drag_docking_active: bool,
    pub popup_open: bool,
    pub pointer_pos: Option<Vec2>,
    pub full_bar_height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromeCollapseState {
    config: ChromeCollapseConfig,
    phase: ChromeCollapsePhase,
    phase_elapsed_ms: f32,
    opacity: f32,
    slide_progress: f32,
}

impl Default for ChromeCollapseState {
    fn default() -> Self {
        Self::new(ChromeCollapseConfig::default())
    }
}

impl ChromeCollapseState {
    #[must_use]
    pub const fn new(config: ChromeCollapseConfig) -> Self {
        Self {
            config,
            phase: ChromeCollapsePhase::Expanded,
            phase_elapsed_ms: 0.0,
            opacity: 1.0,
            slide_progress: 1.0,
        }
    }

    #[must_use]
    pub const fn config(&self) -> ChromeCollapseConfig {
        self.config
    }

    pub fn set_config(&mut self, config: ChromeCollapseConfig) {
        self.config = config;
    }

    #[must_use]
    pub const fn phase(&self) -> ChromeCollapsePhase {
        self.phase
    }

    #[must_use]
    pub const fn phase_elapsed_ms(&self) -> f32 {
        self.phase_elapsed_ms
    }

    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    #[must_use]
    pub const fn slide_progress(&self) -> f32 {
        self.slide_progress
    }

    #[must_use]
    pub const fn is_collapsed(&self) -> bool {
        matches!(self.phase, ChromeCollapsePhase::Collapsed)
    }

    #[must_use]
    pub fn visible_height(&self, full_height: f32) -> f32 {
        full_height.max(0.0) * self.slide_progress.clamp(0.0, 1.0)
    }

    pub fn force_expand(&mut self) {
        self.phase = ChromeCollapsePhase::Expanded;
        self.phase_elapsed_ms = 0.0;
        self.opacity = 1.0;
        self.slide_progress = 1.0;
    }

    pub fn advance(&mut self, dt_ms: f32, input: ChromeCollapseInput) -> bool {
        let prev = *self;
        let dt = dt_ms.max(0.0);

        if !input.allow_chrome_collapse
            || input.is_split
            || input.drag_docking_active
            || input.popup_open
        {
            self.force_expand();
            return *self != prev;
        }

        let bar_h = input.full_bar_height.max(TITLE_BAR_HEIGHT);
        let edge_h = self.config.edge_trigger_height.max(1.0);
        let pointer_in_edge = input
            .pointer_pos
            .is_some_and(|p| p.y >= 0.0 && p.y <= edge_h);
        let pointer_in_bar = input
            .pointer_pos
            .is_some_and(|p| p.y >= 0.0 && p.y <= bar_h);

        match self.phase {
            ChromeCollapsePhase::Collapsed => {
                if pointer_in_edge {
                    self.phase = ChromeCollapsePhase::Expanded;
                    self.phase_elapsed_ms = 0.0;
                    if self.config.slide_in_ms == 0 {
                        self.slide_progress = 1.0;
                        self.opacity = 1.0;
                    } else {
                        let step = (dt / self.config.slide_in_ms as f32).clamp(0.0, 1.0);
                        self.slide_progress = (self.slide_progress + step).clamp(0.0, 1.0);
                        self.opacity = self.slide_progress;
                    }
                } else {
                    self.opacity = 0.0;
                    self.slide_progress = 0.0;
                }
            }
            ChromeCollapsePhase::Expanded => {
                if self.slide_progress < 1.0 {
                    if self.config.slide_in_ms == 0 {
                        self.slide_progress = 1.0;
                        self.opacity = 1.0;
                    } else {
                        let step = (dt / self.config.slide_in_ms as f32).clamp(0.0, 1.0);
                        self.slide_progress = (self.slide_progress + step).min(1.0);
                        self.opacity = self.slide_progress;
                    }
                } else {
                    self.opacity = 1.0;
                }

                if !pointer_in_bar {
                    self.phase = ChromeCollapsePhase::Holding;
                    self.phase_elapsed_ms = 0.0;
                }
            }
            ChromeCollapsePhase::Holding => {
                if pointer_in_bar {
                    self.force_expand();
                } else {
                    self.phase_elapsed_ms += dt;
                    let dwell = self.config.dwell_ms as f32;
                    if self.phase_elapsed_ms >= dwell {
                        let overflow = self.phase_elapsed_ms - dwell;
                        self.phase = ChromeCollapsePhase::FadingOut;
                        self.phase_elapsed_ms = overflow;
                        self.apply_fade_progress();
                    } else {
                        self.opacity = 1.0;
                        self.slide_progress = 1.0;
                    }
                }
            }
            ChromeCollapsePhase::FadingOut => {
                if pointer_in_bar {
                    self.force_expand();
                } else {
                    self.phase_elapsed_ms += dt;
                    self.apply_fade_progress();
                }
            }
        }

        *self != prev
    }

    fn apply_fade_progress(&mut self) {
        let fade = self.config.fade_out_ms as f32;
        if fade <= 0.0 || self.phase_elapsed_ms >= fade {
            self.phase = ChromeCollapsePhase::Collapsed;
            self.phase_elapsed_ms = 0.0;
            self.opacity = 0.0;
            self.slide_progress = 0.0;
        } else {
            let t = (self.phase_elapsed_ms / fade).clamp(0.0, 1.0);
            self.opacity = 1.0 - t;
            self.slide_progress = 1.0 - t;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceTabColorGroupTag {
    pub color_group_id: u64,
    pub title: String,
    pub rgba: [u8; 4],
    pub collapsed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceTabVisualItem {
    pub slot_id: u64,
    pub title: String,
    pub active: bool,
    pub pinned: bool,
    pub closable: bool,
    pub is_nested: bool,
    pub dirty: bool,
    pub badge: Option<String>,
    pub color_group: Option<WorkspaceTabColorGroupTag>,
    pub opacity: f32,
    pub icon: WidgetIcon,
    pub icon_badge: Option<(FluentIcon, Option<Token>)>,
    pub border_highlight: Option<Token>,
}

impl Default for WorkspaceTabVisualItem {
    fn default() -> Self {
        Self {
            slot_id: 0,
            title: String::new(),
            active: false,
            pinned: false,
            closable: false,
            is_nested: false,
            dirty: false,
            badge: None,
            color_group: None,
            opacity: 1.0,
            icon: WidgetIcon::None,
            icon_badge: None,
            border_highlight: None,
        }
    }
}

impl WorkspaceTabVisualItem {
    #[must_use]
    pub fn new(slot_id: u64, title: impl Into<String>) -> Self {
        Self {
            slot_id,
            title: title.into(),
            active: false,
            pinned: false,
            closable: true,
            is_nested: false,
            dirty: false,
            badge: None,
            color_group: None,
            opacity: 1.0,
            icon: WidgetIcon::None,
            icon_badge: None,
            border_highlight: None,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    #[must_use]
    pub fn effective_icon(&self) -> WidgetIcon {
        self.icon.clone()
    }

    #[must_use]
    pub fn with_badge(mut self, badge: Option<String>) -> Self {
        self.badge = badge;
        self
    }

    #[must_use]
    pub fn with_color_group(mut self, color_group: Option<WorkspaceTabColorGroupTag>) -> Self {
        self.color_group = color_group;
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

#[must_use]
pub fn format_unnamed_nested_title(
    first_leaf_title: Option<&str>,
    total_leaf_count: usize,
) -> String {
    let clean_title = first_leaf_title.map(str::trim).filter(|s| !s.is_empty());
    match clean_title {
        Some(title) if total_leaf_count > 1 => format!("{title} +{}", total_leaf_count - 1),
        Some(title) => title.to_owned(),
        None => format!("Workbench · {total_leaf_count}"),
    }
}

#[must_use]
pub const fn workspace_tab_card_node(group_key: u64, slot_id: u64) -> u64 {
    group_key ^ 0x5753_5443_0000_0000u64 ^ slot_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 0x11
}

#[must_use]
pub const fn workspace_tab_close_node(group_key: u64, slot_id: u64) -> u64 {
    group_key ^ 0x5753_5458_0000_0000u64 ^ slot_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 0x22
}

#[must_use]
pub const fn workspace_tab_list_node(group_key: u64) -> u64 {
    group_key ^ 0x5753_4F56_0000_0033u64
}

#[must_use]
pub const fn workspace_tab_scroll_left_node(group_key: u64) -> u64 {
    group_key ^ 0x5753_534C_0000_0034u64
}

#[must_use]
pub const fn workspace_tab_scroll_right_node(group_key: u64) -> u64 {
    group_key ^ 0x5753_5352_0000_0035u64
}

#[must_use]
pub const fn workspace_tab_overflow_node(group_key: u64) -> u64 {
    workspace_tab_list_node(group_key)
}

#[must_use]
pub const fn workspace_tab_add_node(group_key: u64) -> u64 {
    group_key ^ 0x5753_4144_0000_0044u64
}

#[must_use]
pub const fn workspace_tab_add_dropdown_node(group_key: u64) -> u64 {
    group_key ^ 0x5753_4452_0000_0045u64
}

#[must_use]
pub const fn workspace_overflow_item_node(group_key: u64, slot_id: u64) -> u64 {
    group_key ^ 0x5753_4F49_0000_0000u64 ^ slot_id.wrapping_mul(0x517C_C1B7_2722_0A95u64) ^ 0x55
}

#[must_use]
pub const fn workspace_color_group_header_node(group_key: u64, color_group_id: u64) -> u64 {
    group_key
        ^ 0x5753_4347_0000_0000u64
        ^ color_group_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64)
        ^ 0x66
}

#[must_use]
pub const fn workspace_color_group_add_node(group_key: u64, color_group_id: u64) -> u64 {
    group_key
        ^ 0x5753_4341_0000_0000u64
        ^ color_group_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64)
        ^ 0x77
}

#[must_use]
pub const fn workspace_color_group_edit_node(group_key: u64, color_group_id: u64) -> u64 {
    group_key
        ^ 0x5753_4345_0000_0000u64
        ^ color_group_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64)
        ^ 0x88
}

pub const WORKSPACE_COLOR_GROUP_PALETTE_LEN: usize = 9;

#[must_use]
pub const fn workspace_color_group_preset_rgba(index: usize, dark_mode: bool) -> [u8; 4] {
    TabGroupColor::presets()[index % WORKSPACE_COLOR_GROUP_PALETTE_LEN].rgba(dark_mode)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceGroupMergePreview {
    pub dragged_slot_id: u64,
    pub target_slot_id: u64,
    pub rgba: [u8; 4],
}

impl WorkspaceGroupMergePreview {
    #[must_use]
    pub const fn matches_slot(self, slot_id: u64) -> bool {
        self.dragged_slot_id == slot_id || self.target_slot_id == slot_id
    }
}

#[must_use]
pub const fn workspace_color_group_preset_name(index: usize) -> &'static str {
    match index % WORKSPACE_COLOR_GROUP_PALETTE_LEN {
        0 => "Blue",
        1 => "Teal",
        2 => "Green",
        3 => "Yellow",
        4 => "Orange",
        5 => "Red",
        6 => "Purple",
        7 => "Pink",
        _ => "Gray",
    }
}

#[must_use]
pub fn workspace_color_group_contrast_fg(bg_rgba: [u8; 4]) -> [u8; 4] {
    let luma = 0.299 * f32::from(bg_rgba[0])
        + 0.587 * f32::from(bg_rgba[1])
        + 0.114 * f32::from(bg_rgba[2]);
    if luma >= 145.0 {
        [0x14, 0x14, 0x14, 0xFF]
    } else {
        [0xFF, 0xFF, 0xFF, 0xFF]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorGroupHeaderLayout {
    pub color_group_id: u64,
    pub title: String,
    pub rgba: [u8; 4],
    pub collapsed: bool,
    pub contains_active: bool,
    pub member_count: usize,
    pub first_item_index: usize,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceTabStripLayout {
    pub bounds: Rect,
    pub viewport_rect: Rect,
    pub effective_tab_width: f32,
    pub total_content_width: f32,
    pub max_scroll_x: f32,
    pub is_overflowing: bool,
    pub scroll_x: f32,
    pub active_reveal_scroll_x: f32,
    pub tab_rects: Vec<Rect>,
    pub close_rects: Vec<Option<Rect>>,
    pub color_group_headers: Vec<ColorGroupHeaderLayout>,
    pub color_group_bars: Vec<(Rect, [u8; 4])>,
    pub pinned_divider_rect: Option<Rect>,
    pub tab_list_button_rect: Option<Rect>,
    pub scroll_left_button_rect: Option<Rect>,
    pub scroll_right_button_rect: Option<Rect>,
    pub overflow_button_rect: Option<Rect>,
    pub add_button_rect: Option<Rect>,
    pub add_dropdown_button_rect: Option<Rect>,
    pub occupied_right_x: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceTabStripHit {
    CloseButton { index: usize, slot_id: u64 },
    TabCard { index: usize, slot_id: u64 },
    ColorGroupHeader { color_group_id: u64 },
    TabListButton,
    ScrollLeftButton,
    ScrollRightButton,
    OverflowButton,
    AddButton,
    AddDropdownButton,
}

fn is_wide_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    )
}

fn estimate_cjk_aware_text_width(text: &str) -> f32 {
    text.chars()
        .map(|ch| if is_wide_cjk_char(ch) { 13.5 } else { 7.2 })
        .sum()
}

fn estimate_pinned_tab_width(item: &WorkspaceTabVisualItem) -> f32 {
    let trimmed = item.title.trim();
    if trimmed.is_empty() {
        return WORKSPACE_PINNED_TAB_WIDTH;
    }
    let left_pad = SHELL_CHROME_ICON_LEFT_INSET;
    let icon_w = if item.icon != WidgetIcon::None {
        SHELL_CHROME_ICON_SIZE + SHELL_CHROME_ICON_LABEL_GAP
    } else {
        0.0
    };
    let title_w = estimate_cjk_aware_text_width(trimmed);
    let right_pad = 12.0;
    (left_pad + icon_w + title_w + right_pad)
        .clamp(WORKSPACE_PINNED_TAB_WIDTH, WORKSPACE_PINNED_TAB_MAX_WIDTH)
}

fn estimate_color_group_header_width(title: &str, collapsed: bool, member_count: usize) -> f32 {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        if collapsed && member_count > 0 {
            38.0
        } else {
            WORKSPACE_COLOR_GROUP_HEADER_MIN_WIDTH
        }
    } else {
        let char_w = estimate_cjk_aware_text_width(trimmed);
        let extra = if collapsed { 36.0 } else { 24.0 };
        (char_w + extra).clamp(
            WORKSPACE_COLOR_GROUP_HEADER_MIN_WIDTH + 12.0,
            WORKSPACE_COLOR_GROUP_HEADER_MAX_WIDTH,
        )
    }
}

struct ColorGroupRun<'a> {
    first_index: usize,
    tag: &'a WorkspaceTabColorGroupTag,
    contains_active: bool,
    member_count: usize,
    header_width: f32,
}

impl WorkspaceTabStripLayout {
    #[must_use]
    #[expect(clippy::too_many_arguments)]
    pub fn compute(
        bounds: Rect,
        items: &[WorkspaceTabVisualItem],
        scroll_x: f32,
        tab_sizing: TabSizingSettings,
        allow_add: bool,
        add_dropdown: bool,
        fused_style: bool,
        show_tab_list_button: bool,
    ) -> Self {
        let sizing = tab_sizing.sanitized();
        let min_w = sizing.min_width.max(48.0);
        let max_w = sizing.max_width.max(min_w);
        let fixed_w = sizing.clamped_fixed_width();
        let show_add_dropdown = allow_add && add_dropdown;
        let divider_span = TAB_STRIP_ACTION_DIVIDER_GAP * 2.0 + TAB_STRIP_ACTION_DIVIDER_W;
        let add_reserve = if show_add_dropdown {
            WORKSPACE_ADD_BUTTON_WIDTH
                + WORKSPACE_STRIP_BUTTON_GAP
                + divider_span
                + WORKSPACE_ADD_DROPDOWN_WIDTH
        } else if allow_add {
            WORKSPACE_ADD_BUTTON_WIDTH + WORKSPACE_STRIP_BUTTON_GAP
        } else {
            0.0
        };
        let tab_list_reserve = if show_tab_list_button {
            WORKSPACE_TAB_LIST_BUTTON_WIDTH + WORKSPACE_STRIP_BUTTON_GAP
        } else {
            0.0
        };
        let avail_without_overflow = (bounds.size.x - tab_list_reserve - add_reserve).max(0.0);
        let count = items.len();
        let pinned_widths: Vec<f32> = items
            .iter()
            .map(|item| {
                if item.pinned {
                    estimate_pinned_tab_width(item).min(min_w)
                } else {
                    0.0
                }
            })
            .collect();
        let pinned_count = items.iter().filter(|item| item.pinned).count();
        let pinned_total_w: f32 = pinned_widths.iter().sum();

        let mut color_runs: Vec<ColorGroupRun<'_>> = Vec::new();
        let mut idx = 0;
        while idx < count {
            let item = &items[idx];
            if !item.pinned {
                if let Some(tag) = item.color_group.as_ref() {
                    let group_id = tag.color_group_id;
                    let mut end = idx + 1;
                    let mut contains_active = item.active;
                    while end < count {
                        let next = &items[end];
                        if !next.pinned
                            && next
                                .color_group
                                .as_ref()
                                .is_some_and(|t| t.color_group_id == group_id)
                        {
                            contains_active |= next.active;
                            end += 1;
                        } else {
                            break;
                        }
                    }
                    let member_count = end - idx;
                    let header_width =
                        estimate_color_group_header_width(&tag.title, tag.collapsed, member_count);
                    color_runs.push(ColorGroupRun {
                        first_index: idx,
                        tag,
                        contains_active,
                        member_count,
                        header_width,
                    });
                    idx = end;
                    continue;
                }
            }
            idx += 1;
        }

        let visible_regular_count = items
            .iter()
            .filter(|item| {
                !item.pinned && !item.color_group.as_ref().is_some_and(|cg| cg.collapsed)
            })
            .count();
        let headers_total_w: f32 = color_runs
            .iter()
            .map(|run| run.header_width + WORKSPACE_COLOR_GROUP_HEADER_GAP)
            .sum();

        let pinned_divider_after_index = items
            .windows(2)
            .rposition(|pair| pair[0].pinned && !pair[1].pinned);
        let divider_w = if pinned_divider_after_index.is_some() {
            WORKSPACE_PINNED_DIVIDER_GAP
        } else {
            0.0
        };

        let required_regular_min_w = match sizing.mode {
            TabWidthModePreference::Adaptive => min_w,
            TabWidthModePreference::Fixed => fixed_w,
        };
        let min_total = pinned_total_w
            + divider_w
            + headers_total_w
            + visible_regular_count as f32 * required_regular_min_w;
        let is_overflowing = count > 0 && min_total > avail_without_overflow + 0.5;
        let scroll_left_reserve = if is_overflowing {
            WORKSPACE_SCROLL_BUTTON_WIDTH + 2.0
        } else {
            0.0
        };
        let scroll_right_reserve = if is_overflowing {
            WORKSPACE_SCROLL_BUTTON_WIDTH + 2.0
        } else {
            0.0
        };

        let viewport_w = (bounds.size.x
            - tab_list_reserve
            - scroll_left_reserve
            - scroll_right_reserve
            - add_reserve)
            .max(0.0);
        let regular_avail_w = (viewport_w - pinned_total_w - divider_w - headers_total_w).max(0.0);
        let effective_tab_width = if visible_regular_count == 0 {
            if pinned_count > 0 {
                pinned_total_w / pinned_count as f32
            } else {
                match sizing.mode {
                    TabWidthModePreference::Adaptive => max_w,
                    TabWidthModePreference::Fixed => fixed_w,
                }
            }
        } else {
            match sizing.mode {
                TabWidthModePreference::Adaptive => {
                    (regular_avail_w / visible_regular_count as f32).clamp(min_w, max_w)
                }
                TabWidthModePreference::Fixed => fixed_w.min(viewport_w),
            }
        };
        let total_content_width = pinned_total_w
            + divider_w
            + headers_total_w
            + visible_regular_count as f32 * effective_tab_width;
        let max_scroll_x = (total_content_width - viewport_w).max(0.0);
        let clamped_scroll = scroll_x.clamp(0.0, max_scroll_x);

        let _ = fused_style;
        let top_inset = shell_chrome_attached_top_inset(bounds.size.y);
        let card_y = bounds.origin.y + top_inset;
        let card_h = (bounds.size.y - top_inset).max(0.0);

        let viewport_origin_x = bounds.origin.x + tab_list_reserve + scroll_left_reserve;
        let viewport_rect = Rect::new(viewport_origin_x, card_y, viewport_w, card_h);
        let mut tab_rects = Vec::with_capacity(count);
        let mut close_rects = Vec::with_capacity(count);
        let mut color_group_headers = Vec::with_capacity(color_runs.len());
        let mut pinned_divider_rect = None;
        let mut active_reveal_scroll_x = clamped_scroll;
        let mut x_cursor = viewport_origin_x - clamped_scroll;
        let mut next_run_idx = 0usize;

        let pill_h = (card_h - 8.0).clamp(18.0, 24.0).min(card_h);
        let pill_y = card_y + (card_h - pill_h) * 0.5;

        for (index, item) in items.iter().enumerate() {
            if let Some(run) = color_runs.get(next_run_idx) {
                if run.first_index == index {
                    let header_y = if run.tag.collapsed { pill_y } else { card_y };
                    let raw_header = Rect::new(x_cursor, header_y, run.header_width, pill_h);
                    let vis_header = raw_header.intersect(&viewport_rect);
                    color_group_headers.push(ColorGroupHeaderLayout {
                        color_group_id: run.tag.color_group_id,
                        title: run.tag.title.clone(),
                        rgba: run.tag.rgba,
                        collapsed: run.tag.collapsed,
                        contains_active: run.contains_active,
                        member_count: run.member_count,
                        first_item_index: run.first_index,
                        rect: vis_header,
                    });
                    x_cursor += run.header_width + WORKSPACE_COLOR_GROUP_HEADER_GAP;
                    next_run_idx += 1;
                }
            }

            let collapsed_member =
                !item.pinned && item.color_group.as_ref().is_some_and(|cg| cg.collapsed);
            if collapsed_member {
                if item.active {
                    let content_left = x_cursor - viewport_origin_x + clamped_scroll;
                    active_reveal_scroll_x = if max_scroll_x <= 0.0 {
                        0.0
                    } else if content_left < clamped_scroll {
                        content_left.clamp(0.0, max_scroll_x)
                    } else if content_left > clamped_scroll + viewport_w {
                        (content_left - viewport_w).clamp(0.0, max_scroll_x)
                    } else {
                        clamped_scroll
                    };
                }
                tab_rects.push(Rect::new(x_cursor, card_y, 0.0, card_h));
                close_rects.push(None);
            } else {
                let item_w = if item.pinned {
                    pinned_widths[index]
                } else {
                    effective_tab_width
                };
                let content_left = x_cursor - viewport_origin_x + clamped_scroll;
                let content_right = content_left + item_w;
                if item.active {
                    active_reveal_scroll_x = if max_scroll_x <= 0.0 {
                        0.0
                    } else if item_w >= viewport_w || content_left < clamped_scroll {
                        content_left.clamp(0.0, max_scroll_x)
                    } else if content_right > clamped_scroll + viewport_w {
                        (content_right - viewport_w).clamp(0.0, max_scroll_x)
                    } else {
                        clamped_scroll
                    };
                }
                let raw = Rect::new(x_cursor, card_y, item_w, card_h);
                x_cursor += item_w;

                let visible = raw.intersect(&viewport_rect);
                let close =
                    if item.closable && !item.pinned && visible.size.x >= TAB_CLOSE_HIT_SIZE + 16.0
                    {
                        let hit_size = TAB_CLOSE_HIT_SIZE.min(visible.size.y.max(1.0));
                        Some(Rect::new(
                            visible.max().x - hit_size - 4.0,
                            visible.origin.y + (visible.size.y - hit_size) * 0.5,
                            hit_size,
                            hit_size,
                        ))
                    } else {
                        None
                    };
                tab_rects.push(visible);
                close_rects.push(close);
            }

            if pinned_divider_after_index == Some(index) {
                let div_h = (card_h - 12.0).max(8.0).min(card_h);
                let raw_div = Rect::new(
                    x_cursor + (WORKSPACE_PINNED_DIVIDER_GAP - 1.0) * 0.5,
                    card_y + (card_h - div_h) * 0.5,
                    1.0,
                    div_h,
                );
                let vis_div = raw_div.intersect(&viewport_rect);
                if vis_div.size.x > 0.0 && vis_div.size.y > 0.0 {
                    pinned_divider_rect = Some(vis_div);
                }
                x_cursor += WORKSPACE_PINNED_DIVIDER_GAP;
            }
        }

        let btn_h = WORKSPACE_OVERFLOW_BUTTON_HEIGHT.min(card_h.max(1.0));
        let btn_y = card_y + (card_h - btn_h) * 0.5;

        let tab_list_button_rect = if show_tab_list_button {
            Some(Rect::new(
                bounds.origin.x,
                btn_y,
                WORKSPACE_TAB_LIST_BUTTON_WIDTH,
                btn_h,
            ))
        } else {
            None
        };

        let scroll_left_button_rect = if is_overflowing {
            Some(Rect::new(
                bounds.origin.x + tab_list_reserve,
                btn_y,
                WORKSPACE_SCROLL_BUTTON_WIDTH,
                btn_h,
            ))
        } else {
            None
        };

        let mut cursor_x = if is_overflowing {
            viewport_rect.max().x
        } else {
            viewport_rect.origin.x + total_content_width.min(viewport_w)
        };

        let scroll_right_button_rect = if is_overflowing {
            cursor_x += 2.0;
            let r = Rect::new(cursor_x, btn_y, WORKSPACE_SCROLL_BUTTON_WIDTH, btn_h);
            cursor_x += WORKSPACE_SCROLL_BUTTON_WIDTH;
            Some(r)
        } else {
            None
        };

        let overflow_button_rect = None;

        let add_button_rect = if allow_add {
            cursor_x += WORKSPACE_STRIP_BUTTON_GAP;
            let r = Rect::new(cursor_x, btn_y, WORKSPACE_ADD_BUTTON_WIDTH, btn_h);
            cursor_x += WORKSPACE_ADD_BUTTON_WIDTH;
            Some(r)
        } else {
            None
        };

        let add_dropdown_button_rect = if show_add_dropdown {
            cursor_x += divider_span;
            let r = Rect::new(cursor_x, btn_y, WORKSPACE_ADD_DROPDOWN_WIDTH, btn_h);
            cursor_x += WORKSPACE_ADD_DROPDOWN_WIDTH;
            Some(r)
        } else {
            None
        };

        let occupied_right_x = cursor_x.min(bounds.max().x);

        let mut color_group_bars = Vec::with_capacity(color_group_headers.len());
        for header in &color_group_headers {
            if header.collapsed || header.member_count == 0 {
                continue;
            }
            let mut span_left = f32::INFINITY;
            let mut span_right = f32::NEG_INFINITY;
            if header.rect.size.x > 0.5 {
                span_left = span_left.min(header.rect.origin.x);
                span_right = span_right.max(header.rect.max().x);
            }
            let end_idx = (header.first_item_index + header.member_count).min(tab_rects.len());
            for member_rect in &tab_rects[header.first_item_index..end_idx] {
                if member_rect.size.x > 0.5 {
                    span_left = span_left.min(member_rect.origin.x);
                    span_right = span_right.max(member_rect.max().x);
                }
            }
            if span_right > span_left + 1.0 {
                let raw_bar = Rect::new(
                    span_left,
                    card_y,
                    span_right - span_left,
                    WORKSPACE_COLOR_GROUP_BAR_HEIGHT,
                );
                let vis_bar = raw_bar.intersect(&viewport_rect);
                if vis_bar.size.x > 0.5 && vis_bar.size.y > 0.5 {
                    color_group_bars.push((vis_bar, header.rgba));
                }
            }
        }

        Self {
            bounds,
            viewport_rect,
            effective_tab_width,
            total_content_width,
            max_scroll_x,
            is_overflowing,
            scroll_x: clamped_scroll,
            active_reveal_scroll_x,
            tab_rects,
            close_rects,
            color_group_headers,
            color_group_bars,
            pinned_divider_rect,
            tab_list_button_rect,
            scroll_left_button_rect,
            scroll_right_button_rect,
            overflow_button_rect,
            add_button_rect,
            add_dropdown_button_rect,
            occupied_right_x,
        }
    }

    #[must_use]
    pub fn hit_test(
        &self,
        items: &[WorkspaceTabVisualItem],
        pos: Vec2,
    ) -> Option<WorkspaceTabStripHit> {
        if let Some(tl) = self.tab_list_button_rect {
            if tl.contains_point(pos) {
                return Some(WorkspaceTabStripHit::TabListButton);
            }
        }
        if let Some(sl) = self.scroll_left_button_rect {
            if sl.contains_point(pos) {
                return Some(WorkspaceTabStripHit::ScrollLeftButton);
            }
        }
        if let Some(sr) = self.scroll_right_button_rect {
            if sr.contains_point(pos) {
                return Some(WorkspaceTabStripHit::ScrollRightButton);
            }
        }
        if let Some(ov) = self.overflow_button_rect {
            if ov.contains_point(pos) {
                return Some(WorkspaceTabStripHit::OverflowButton);
            }
        }
        if let Some(add) = self.add_button_rect {
            if add.contains_point(pos) {
                return Some(WorkspaceTabStripHit::AddButton);
            }
        }
        if let Some(dropdown) = self.add_dropdown_button_rect {
            if dropdown.contains_point(pos) {
                return Some(WorkspaceTabStripHit::AddDropdownButton);
            }
        }
        for header in &self.color_group_headers {
            if header.rect.size.x > 0.0
                && header.rect.size.y > 0.0
                && header.rect.contains_point(pos)
            {
                return Some(WorkspaceTabStripHit::ColorGroupHeader {
                    color_group_id: header.color_group_id,
                });
            }
        }
        for (index, item) in items.iter().enumerate() {
            if let Some(Some(close)) = self.close_rects.get(index) {
                if close.contains_point(pos) {
                    return Some(WorkspaceTabStripHit::CloseButton {
                        index,
                        slot_id: item.slot_id,
                    });
                }
            }
            if let Some(rect) = self.tab_rects.get(index) {
                if rect.size.x > 0.0 && rect.size.y > 0.0 && rect.contains_point(pos) {
                    return Some(WorkspaceTabStripHit::TabCard {
                        index,
                        slot_id: item.slot_id,
                    });
                }
            }
        }
        None
    }

    #[must_use]
    pub fn apply_wheel_scroll(&self, wheel_delta: Vec2) -> f32 {
        if self.max_scroll_x <= 0.0 {
            return 0.0;
        }
        let primary = if wheel_delta.x.abs() > 0.01 {
            wheel_delta.x
        } else {
            -wheel_delta.y
        };
        (self.scroll_x + primary * 40.0).clamp(0.0, self.max_scroll_x)
    }

    #[must_use]
    pub fn can_scroll_left(&self) -> bool {
        self.is_overflowing && self.scroll_x > 0.5
    }

    #[must_use]
    pub fn can_scroll_right(&self) -> bool {
        self.is_overflowing && self.scroll_x < self.max_scroll_x - 0.5
    }

    #[must_use]
    pub fn step_scroll_left(&self) -> f32 {
        let step = self.effective_tab_width.max(40.0);
        (self.scroll_x - step).clamp(0.0, self.max_scroll_x)
    }

    #[must_use]
    pub fn step_scroll_right(&self) -> f32 {
        let step = self.effective_tab_width.max(40.0);
        (self.scroll_x + step).clamp(0.0, self.max_scroll_x)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleBarInlineSlotSpec {
    pub min_width: f32,
    pub preferred_width: f32,
    pub height: f32,
    pub enter_buffer: f32,
    pub horizontal_gap: f32,
    pub right_reserved_width: f32,
    pub was_docked: bool,
    pub center_in_bar: bool,
}

impl Default for TitleBarInlineSlotSpec {
    fn default() -> Self {
        Self {
            min_width: 180.0,
            preferred_width: 240.0,
            height: 28.0,
            enter_buffer: 24.0,
            horizontal_gap: 12.0,
            right_reserved_width: 0.0,
            was_docked: false,
            center_in_bar: false,
        }
    }
}

impl TitleBarInlineSlotSpec {
    #[must_use]
    pub const fn new(min_width: f32, preferred_width: f32) -> Self {
        Self {
            min_width,
            preferred_width,
            height: 28.0,
            enter_buffer: 24.0,
            horizontal_gap: 12.0,
            right_reserved_width: 0.0,
            was_docked: false,
            center_in_bar: false,
        }
    }

    #[must_use]
    pub const fn with_height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    #[must_use]
    pub const fn with_enter_buffer(mut self, enter_buffer: f32) -> Self {
        self.enter_buffer = enter_buffer;
        self
    }

    #[must_use]
    pub const fn with_horizontal_gap(mut self, horizontal_gap: f32) -> Self {
        self.horizontal_gap = horizontal_gap;
        self
    }

    #[must_use]
    pub const fn with_right_reserved_width(mut self, right_reserved_width: f32) -> Self {
        self.right_reserved_width = right_reserved_width;
        self
    }

    #[must_use]
    pub const fn with_was_docked(mut self, was_docked: bool) -> Self {
        self.was_docked = was_docked;
        self
    }

    #[must_use]
    pub const fn with_center_in_bar(mut self, center_in_bar: bool) -> Self {
        self.center_in_bar = center_in_bar;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FusedTitleBarLayout {
    pub bar_rect: Rect,
    pub tab_strip: WorkspaceTabStripLayout,
    pub drag_strip_rect: Rect,
    pub inline_slot_rect: Option<Rect>,
    pub caption_buttons_rect: Rect,
}

#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_fused_title_bar_layout(
    bar_rect: Rect,
    items: &[WorkspaceTabVisualItem],
    scroll_x: f32,
    tab_sizing: TabSizingSettings,
    allow_add: bool,
    add_dropdown: bool,
    show_tab_list_button: bool,
    left_reserved_width: f32,
    caption_buttons_width: f32,
) -> FusedTitleBarLayout {
    compute_fused_title_bar_layout_with_inline_slot(
        bar_rect,
        items,
        scroll_x,
        tab_sizing,
        allow_add,
        add_dropdown,
        show_tab_list_button,
        left_reserved_width,
        caption_buttons_width,
        None,
    )
}

#[must_use]
pub fn resolve_title_bar_inline_slot(
    bar_rect: Rect,
    left_occupied_right_x: f32,
    caption_buttons_width: f32,
    inline_slot_spec: Option<TitleBarInlineSlotSpec>,
) -> (Rect, Option<Rect>) {
    let total_w = bar_rect.size.x.max(0.0);
    let caption_w = caption_buttons_width.max(0.0).min(total_w);
    let caption_left_x = bar_rect.max().x - caption_w;
    let drag_start_x = left_occupied_right_x.clamp(bar_rect.origin.x, caption_left_x);
    let full_drag_w = (caption_left_x - drag_start_x).max(0.0);

    if let Some(spec) = inline_slot_spec {
        let min_w = spec.min_width.max(0.0);
        let preferred_w = spec.preferred_width.max(min_w);
        let enter_buf = spec.enter_buffer.max(0.0);
        let gap = spec.horizontal_gap.max(0.0);
        let right_reserved = spec.right_reserved_width.max(0.0);

        let right_edge = (caption_left_x - right_reserved).max(drag_start_x);
        let usable_span = (right_edge - drag_start_x).max(0.0);
        let required_min_drag = TITLE_BAR_MIN_DRAG_WIDTH;

        if spec.center_in_bar {
            let bar_center_x = bar_rect.origin.x + total_w * 0.5;
            let left_limit = drag_start_x + required_min_drag.max(gap);
            let right_limit = right_edge - gap;
            let centered_available = 2.0
                * (bar_center_x - left_limit)
                    .max(0.0)
                    .min((right_limit - bar_center_x).max(0.0));
            let can_dock = if spec.was_docked {
                min_w > 0.0 && centered_available >= min_w
            } else {
                min_w > 0.0 && centered_available >= min_w + enter_buf
            };
            if can_dock {
                let slot_w = centered_available.min(preferred_w).max(min_w);
                let slot_h = spec.height.max(0.0).min(bar_rect.size.y.max(0.0));
                let slot_x = bar_center_x - slot_w * 0.5;
                let slot_y = bar_rect.origin.y + (bar_rect.size.y - slot_h).max(0.0) * 0.5;
                let drag_w = (slot_x - drag_start_x).max(0.0);
                (
                    Rect::new(drag_start_x, bar_rect.origin.y, drag_w, bar_rect.size.y),
                    Some(Rect::new(slot_x, slot_y, slot_w, slot_h)),
                )
            } else {
                (
                    Rect::new(
                        drag_start_x,
                        bar_rect.origin.y,
                        full_drag_w,
                        bar_rect.size.y,
                    ),
                    None,
                )
            }
        } else {
            let available_for_slot = (usable_span - required_min_drag - gap * 2.0).max(0.0);

            let can_dock = if spec.was_docked {
                min_w > 0.0 && available_for_slot >= min_w
            } else {
                preferred_w > 0.0 && available_for_slot >= preferred_w + enter_buf
            };

            if can_dock {
                let slot_w = available_for_slot.min(preferred_w).max(min_w);
                let slot_h = spec.height.max(0.0).min(bar_rect.size.y.max(0.0));
                let slot_x = (right_edge - gap - slot_w).max(drag_start_x + required_min_drag);
                let slot_y = bar_rect.origin.y + (bar_rect.size.y - slot_h).max(0.0) * 0.5;
                let drag_w = (slot_x - drag_start_x).max(0.0);
                (
                    Rect::new(drag_start_x, bar_rect.origin.y, drag_w, bar_rect.size.y),
                    Some(Rect::new(slot_x, slot_y, slot_w, slot_h)),
                )
            } else {
                (
                    Rect::new(
                        drag_start_x,
                        bar_rect.origin.y,
                        full_drag_w,
                        bar_rect.size.y,
                    ),
                    None,
                )
            }
        }
    } else {
        (
            Rect::new(
                drag_start_x,
                bar_rect.origin.y,
                full_drag_w,
                bar_rect.size.y,
            ),
            None,
        )
    }
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn compute_fused_title_bar_layout_with_inline_slot(
    bar_rect: Rect,
    items: &[WorkspaceTabVisualItem],
    scroll_x: f32,
    tab_sizing: TabSizingSettings,
    allow_add: bool,
    add_dropdown: bool,
    show_tab_list_button: bool,
    left_reserved_width: f32,
    caption_buttons_width: f32,
    inline_slot_spec: Option<TitleBarInlineSlotSpec>,
) -> FusedTitleBarLayout {
    let total_w = bar_rect.size.x.max(0.0);
    let caption_w = caption_buttons_width.max(0.0).min(total_w);
    let caption_buttons_rect = Rect::new(
        bar_rect.max().x - caption_w,
        bar_rect.origin.y,
        caption_w,
        bar_rect.size.y,
    );

    let min_left_inset = if show_tab_list_button {
        4.0
    } else {
        SHELL_CHROME_LEFT_INSET
    };
    let left_pad = left_reserved_width
        .max(min_left_inset)
        .min((total_w - caption_w).max(0.0));
    let remaining_after_caption = (total_w - caption_w - left_pad).max(0.0);
    let min_drag = TITLE_BAR_MIN_DRAG_WIDTH.min(remaining_after_caption);
    let max_tab_strip_w = (remaining_after_caption - min_drag).max(0.0);

    let tab_strip_bounds = Rect::new(
        bar_rect.origin.x + left_pad,
        bar_rect.origin.y,
        max_tab_strip_w,
        bar_rect.size.y,
    );
    let tab_strip = WorkspaceTabStripLayout::compute(
        tab_strip_bounds,
        items,
        scroll_x,
        tab_sizing,
        allow_add,
        add_dropdown,
        true,
        show_tab_list_button,
    );

    let drag_start_x = tab_strip
        .occupied_right_x
        .min(caption_buttons_rect.origin.x);
    let (drag_strip_rect, inline_slot_rect) =
        resolve_title_bar_inline_slot(bar_rect, drag_start_x, caption_w, inline_slot_spec);

    FusedTitleBarLayout {
        bar_rect,
        tab_strip,
        drag_strip_rect,
        inline_slot_rect,
        caption_buttons_rect,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NestedFrameMetrics {
    pub depth: usize,
    pub inherited_top_inset: f32,
    pub own_header_height: f32,
    pub child_top_inset: f32,
    pub surface_token: Token,
    pub border_token: Token,
    pub focus_border_token: Token,
}

impl NestedFrameMetrics {
    #[must_use]
    pub fn resolve(depth: usize, inherited_top_inset: f32, own_header_height: f32) -> Self {
        let inherited = inherited_top_inset.max(0.0);
        let own = own_header_height.max(0.0);
        Self {
            depth,
            inherited_top_inset: inherited,
            own_header_height: own,
            child_top_inset: inherited + own,
            surface_token: Token::workspace_nested_bg(depth),
            border_token: Token::workspace_nested_border(depth),
            focus_border_token: Token::WORKSPACE_PANE_FOCUS_BORDER,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceTabStripWidget {
    pub group_key: u64,
    pub items: Vec<WorkspaceTabVisualItem>,
    pub scroll_x: f32,
    pub tab_sizing: TabSizingSettings,
    pub allow_add: bool,
    pub add_dropdown: bool,
    pub show_tab_list_button: bool,
    pub fused_style: bool,
    pub left_reserved_width: f32,
    pub caption_reserved_width: f32,
    pub drag_hit_id: Option<u64>,
    pub z_layer: WorkspaceZLayer,
    pub opacity: f32,
    pub interaction_blocked: bool,
    pub group_merge_preview: Option<WorkspaceGroupMergePreview>,
    pub hovered_action_node: Option<u64>,
    pub pressed_action_node: Option<u64>,
    pub focused_action_node: Option<u64>,
    pub tab_visual_offsets: Vec<f32>,
}

impl WorkspaceTabStripWidget {
    #[must_use]
    pub fn embedded(group_key: u64, items: Vec<WorkspaceTabVisualItem>) -> Self {
        Self {
            group_key,
            items,
            scroll_x: 0.0,
            tab_sizing: TabSizingSettings::default(),
            allow_add: true,
            add_dropdown: false,
            show_tab_list_button: true,
            fused_style: false,
            left_reserved_width: 0.0,
            caption_reserved_width: 0.0,
            drag_hit_id: None,
            z_layer: WorkspaceZLayer::WorkspacePane,
            opacity: 1.0,
            interaction_blocked: false,
            group_merge_preview: None,
            hovered_action_node: None,
            pressed_action_node: None,
            focused_action_node: None,
            tab_visual_offsets: Vec::new(),
        }
    }

    #[must_use]
    pub fn fused(
        group_key: u64,
        items: Vec<WorkspaceTabVisualItem>,
        caption_reserved_width: f32,
        drag_hit_id: u64,
    ) -> Self {
        Self {
            group_key,
            items,
            scroll_x: 0.0,
            tab_sizing: TabSizingSettings::default(),
            allow_add: true,
            add_dropdown: false,
            show_tab_list_button: true,
            fused_style: true,
            left_reserved_width: 0.0,
            caption_reserved_width,
            drag_hit_id: Some(drag_hit_id),
            z_layer: WorkspaceZLayer::FusedTabStrip,
            opacity: 1.0,
            interaction_blocked: false,
            group_merge_preview: None,
            hovered_action_node: None,
            pressed_action_node: None,
            focused_action_node: None,
            tab_visual_offsets: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_tab_visual_offsets(mut self, offsets: Vec<f32>) -> Self {
        self.tab_visual_offsets = offsets;
        self
    }

    #[must_use]
    pub const fn with_show_tab_list_button(mut self, enabled: bool) -> Self {
        self.show_tab_list_button = enabled;
        self
    }

    #[must_use]
    pub const fn with_add_dropdown(mut self, enabled: bool) -> Self {
        self.add_dropdown = enabled;
        self
    }

    #[must_use]
    pub const fn with_action_pointer_state(
        mut self,
        hovered_action_node: Option<u64>,
        pressed_action_node: Option<u64>,
        focused_action_node: Option<u64>,
    ) -> Self {
        self.hovered_action_node = hovered_action_node;
        self.pressed_action_node = pressed_action_node;
        self.focused_action_node = focused_action_node;
        self
    }

    #[must_use]
    pub const fn with_pointer_state(
        self,
        hovered_node: Option<u64>,
        pressed_node: Option<u64>,
        focused_node: Option<u64>,
    ) -> Self {
        self.with_action_pointer_state(hovered_node, pressed_node, focused_node)
    }

    #[must_use]
    fn node_pointer_phase(&self, target_key: u64) -> PointerPhase {
        if self.interaction_blocked {
            PointerPhase::Idle
        } else if self.pressed_action_node == Some(target_key) {
            PointerPhase::Pressed
        } else if self.hovered_action_node == Some(target_key) {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        }
    }

    #[must_use]
    fn action_control_state(&self, action_key: u64) -> ControlState {
        let phase = self.node_pointer_phase(action_key);
        let focused = self.focused_action_node == Some(action_key);
        ControlState {
            phase,
            focused,
            focus_visible: focused,
            disabled: self.interaction_blocked,
            selected: false,
        }
    }

    #[must_use]
    pub fn format_unnamed_nested_title(
        first_leaf_title: Option<&str>,
        total_leaf_count: usize,
    ) -> String {
        format_unnamed_nested_title(first_leaf_title, total_leaf_count)
    }
}

#[cfg(test)]
fn emit_tab_close_glyph(
    close_rect: Rect,
    color: Token,
    z: u16,
    opacity: f32,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    crate::shell_chrome_tabs::emit_shell_chrome_close_glyph(
        close_rect, color, z, opacity, primitives, payloads,
    );
}

#[cfg(test)]
fn emit_tab_pin_glyph(
    origin_x: f32,
    center_y: f32,
    color: Token,
    z: u16,
    opacity: f32,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let top_y = center_y - 5.5;
    let mut head = surface(Rect::new(origin_x + 2.0, top_y, 6.0, 3.0), 1.5, color, z);
    head.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    primitives.push(head);

    let mut collar = surface(
        Rect::new(origin_x + 1.0, top_y + 3.5, 8.0, 2.0),
        1.0,
        color,
        z,
    );
    collar.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    primitives.push(collar);

    crate::primitive::curve_stroke(
        [origin_x + 5.0, top_y + 5.5],
        [origin_x + 5.0, top_y + 10.5],
        1.3,
        color,
        z,
        primitives,
        payloads,
    );
    if let Some(needle) = primitives.last_mut() {
        needle.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    }
}

fn rgba_surface(
    rect: Rect,
    radius: f32,
    rgba: [u8; 4],
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [radius; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.fill_token_or_uv = pack_rgba8(rgba);
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits(),
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    prim
}

fn rgba_outlined(
    rect: Rect,
    radius: f32,
    fill_rgba: [u8; 4],
    border_rgba: [u8; 4],
    border_width: f32,
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [radius; 4],
        Token::NONE,
        Token::NONE,
        border_width,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.fill_token_or_uv = pack_rgba8(fill_rgba);
    prim.border_token_or_tex = pack_rgba8(border_rgba);
    prim.border_width = f16::f32_to_f16(border_width);
    let flags = PrimFlags::with_sub(
        SubElement::Background,
        PrimFlags(PrimFlags::DIRECT_RGBA_FILL.bits() | PrimFlags::DIRECT_RGBA_BORDER.bits()),
    );
    prim.prim_type_and_flags =
        GpuPrimitiveInstance::pack_type(PrimType::RoundedRect, BlendMode::Normal, flags.bits());
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    prim
}

impl UiWidget for WorkspaceTabStripWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Horizontal,
            activation: unbound_input::RovingActivation::ManualActivate,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let h = if self.fused_style {
            TITLE_BAR_FUSED_HEIGHT
        } else {
            36.0
        };
        Vec2::new(320.0, h)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = { false };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 || self.opacity <= 0.001 {
            return out;
        }

        let base_z = self.z_layer.z_base();
        let hit_layer = self.z_layer.hit_layer();
        let opacity = self.opacity.clamp(0.0, 1.0);

        let mut bg = surface(
            rect,
            0.0,
            if self.fused_style {
                Token::HEADER_BG
            } else {
                Token::SURFACE_SUNKEN
            },
            base_z,
        );
        bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(base_z, opacity);
        out.primitives.push(bg);

        let (strip_layout, drag_strip_opt) = if self.fused_style {
            let fused = compute_fused_title_bar_layout(
                rect,
                &self.items,
                self.scroll_x,
                self.tab_sizing,
                self.allow_add,
                self.add_dropdown,
                self.show_tab_list_button,
                self.left_reserved_width,
                self.caption_reserved_width,
            );
            (fused.tab_strip, Some(fused.drag_strip_rect))
        } else {
            (
                WorkspaceTabStripLayout::compute(
                    rect,
                    &self.items,
                    self.scroll_x,
                    self.tab_sizing,
                    self.allow_add,
                    self.add_dropdown,
                    false,
                    self.show_tab_list_button,
                ),
                None,
            )
        };

        if let Some(drag_rect) = drag_strip_opt {
            if drag_rect.size.x > 0.0 && drag_rect.size.y > 0.0 && !self.interaction_blocked {
                let drag_id = self.drag_hit_id.unwrap_or(node);
                out.hit = Some(HitRegion::new(
                    drag_id,
                    unbound_input::HitLayer::Canvas,
                    0,
                    drag_rect,
                ));
            }
        } else if !self.interaction_blocked {
            out.hit = Some(HitRegion::new(
                node,
                unbound_input::HitLayer::Canvas,
                0,
                rect,
            ));
        }

        let card_z = base_z.saturating_add(20);
        let text_z = base_z.saturating_add(30);
        let close_z = base_z.saturating_add(40);

        for header in &strip_layout.color_group_headers {
            let h_rect = header.rect;
            if h_rect.size.x <= 0.5 || h_rect.size.y <= 0.5 {
                continue;
            }
            let header_z = card_z.saturating_add(4);
            let pill_radius = 6.0_f32.min(h_rect.size.y * 0.5);
            out.primitives.push(rgba_surface(
                h_rect,
                pill_radius,
                header.rgba,
                header_z,
                opacity,
            ));
            if !header.collapsed && h_rect.size.x > pill_radius {
                let cap_w = pill_radius.min(h_rect.size.x);
                let cap_h = (WORKSPACE_COLOR_GROUP_BAR_HEIGHT + 2.0).min(h_rect.size.y);
                out.primitives.push(rgba_surface(
                    Rect::new(h_rect.max().x - cap_w, h_rect.origin.y, cap_w, cap_h),
                    0.5,
                    header.rgba,
                    header_z,
                    opacity,
                ));
            }

            if header.collapsed && header.contains_active {
                let mut ring = outlined(
                    h_rect,
                    pill_radius,
                    Token::NONE,
                    Token::ACCENT,
                    1.5,
                    0.0,
                    header_z.saturating_add(1),
                );
                ring.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(header_z.saturating_add(1), opacity);
                out.primitives.push(ring);
            }

            let trimmed_title = header.title.trim();
            let show_label = if !trimmed_title.is_empty() {
                if header.collapsed && header.member_count > 0 {
                    Some(format!("{trimmed_title} {}", header.member_count))
                } else {
                    Some(trimmed_title.to_owned())
                }
            } else if header.collapsed && header.member_count > 0 {
                Some(header.member_count.to_string())
            } else {
                None
            };

            let fg_rgba = workspace_color_group_contrast_fg(header.rgba);
            if let Some(label) = show_label {
                let label_rect = Rect::new(
                    h_rect.origin.x + 6.0,
                    h_rect.origin.y,
                    (h_rect.size.x - 12.0).max(4.0),
                    h_rect.size.y,
                );
                let shaped = text_ctx.shape_line_ellipsized(
                    &label,
                    label_rect,
                    11.0,
                    600,
                    AlignX::Center,
                    AlignY::Middle,
                );
                glyphs_colored(
                    &shaped,
                    SpanColor::Rgba(fg_rgba),
                    opacity,
                    text_z,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            } else {
                let dot_size = 6.0_f32.min((h_rect.size.y - 8.0).max(4.0));
                let dot_rect = Rect::new(
                    h_rect.origin.x + (h_rect.size.x - dot_size) * 0.5,
                    h_rect.origin.y + (h_rect.size.y - dot_size) * 0.5,
                    dot_size,
                    dot_size,
                );
                out.primitives.push(rgba_surface(
                    dot_rect,
                    dot_size * 0.5,
                    fg_rgba,
                    text_z,
                    opacity,
                ));
            }

            if !self.interaction_blocked {
                let header_key =
                    workspace_color_group_header_node(self.group_key, header.color_group_id);
                out.sub_hits.push(
                    HitRegion::new(
                        header_key,
                        hit_layer,
                        u32::from(header_z.saturating_add(1)),
                        h_rect,
                    )
                    .with_cursor(CursorKind::Pointer),
                );
            }
        }

        for (bar_rect, bar_rgba) in &strip_layout.color_group_bars {
            out.primitives.push(rgba_surface(
                *bar_rect,
                1.0,
                *bar_rgba,
                card_z.saturating_add(5),
                opacity,
            ));
        }

        let chrome_tokens = ShellChromeTabTokens::attached();
        for (index, item) in self.items.iter().enumerate() {
            let raw_card_rect = strip_layout.tab_rects[index];
            if raw_card_rect.size.x <= 0.5 || raw_card_rect.size.y <= 0.5 {
                continue;
            }
            let dx = self
                .tab_visual_offsets
                .get(index)
                .copied()
                .filter(|v| v.is_finite() && v.abs() >= 0.01)
                .unwrap_or(0.0);
            let mut card_rect = raw_card_rect;
            card_rect.origin.x += dx;
            let close_rect_shifted = strip_layout.close_rects[index].map(|mut r| {
                r.origin.x += dx;
                r
            });
            let card_key = workspace_tab_card_node(self.group_key, item.slot_id);
            let card_phase = self.node_pointer_phase(card_key);
            let (card_border, card_border_w) = if let Some(highlight) = item.border_highlight {
                (highlight, 1.5)
            } else {
                (Token::NONE, 0.0)
            };
            out.primitives.push(emit_shell_chrome_tab_card_surface(
                card_rect,
                item.active,
                false,
                card_phase,
                chrome_tokens,
                card_border,
                card_border_w,
                card_z,
                opacity,
            ));

            let next_visible_idx =
                ((index + 1)..self.items.len()).find(|&ni| strip_layout.tab_rects[ni].size.x > 0.5);
            let next_active_or_hot = next_visible_idx.is_some_and(|ni| {
                let next_item = &self.items[ni];
                let next_key = workspace_tab_card_node(self.group_key, next_item.slot_id);
                next_item.active || self.node_pointer_phase(next_key) != PointerPhase::Idle
            });
            let is_pinned_boundary = strip_layout.pinned_divider_rect.is_some()
                && item.pinned
                && self.items.get(index + 1).is_some_and(|n| !n.pinned);
            let next_moving = next_visible_idx.is_some_and(|ni| {
                self.tab_visual_offsets
                    .get(ni)
                    .copied()
                    .is_some_and(|v| v.is_finite() && v.abs() >= 0.5)
            });
            let show_divider = !item.active
                && card_phase == PointerPhase::Idle
                && next_visible_idx.is_some()
                && !next_active_or_hot
                && !is_pinned_boundary
                && dx.abs() < 0.5
                && !next_moving;
            out.primitives.push(emit_shell_chrome_tab_divider(
                card_rect,
                show_divider,
                chrome_tokens.divider,
                card_z,
                opacity,
            ));

            out.primitives.extend(emit_shell_chrome_concave_flares(
                card_rect,
                item.active,
                chrome_tokens.active_fill,
                card_z,
                opacity,
            ));

            if item.active
                && let Some(ref cg) = item.color_group
                && !cg.collapsed
            {
                let soft_border = [cg.rgba[0], cg.rgba[1], cg.rgba[2], 140];
                out.primitives.push(rgba_outlined(
                    card_rect,
                    TAB_SHELL_CORNER_RADIUS,
                    [0, 0, 0, 0],
                    soft_border,
                    1.0,
                    card_z.saturating_add(4),
                    opacity,
                ));
            }

            if let Some(preview) = self.group_merge_preview
                && preview.matches_slot(item.slot_id)
            {
                out.primitives.push(rgba_outlined(
                    card_rect,
                    TAB_SHELL_CORNER_RADIUS,
                    [preview.rgba[0], preview.rgba[1], preview.rgba[2], 32],
                    preview.rgba,
                    2.0,
                    card_z.saturating_add(6),
                    opacity,
                ));
            }

            if item.color_group.is_none() && item.is_nested && card_rect.size.x > 8.0 {
                let mut nested_bar = surface(
                    Rect::new(
                        card_rect.origin.x + 4.0,
                        card_rect.origin.y,
                        (card_rect.size.x - 8.0).max(2.0),
                        2.0,
                    ),
                    1.0,
                    Token::ACCENT,
                    card_z.saturating_add(5),
                );
                nested_bar.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(card_z.saturating_add(5), opacity);
                out.primitives.push(nested_bar);
            }

            let card_cy = card_rect.origin.y + card_rect.size.y * 0.5;
            let mut content_left = card_rect.origin.x + SHELL_CHROME_ICON_LEFT_INSET;
            let mut content_right =
                close_rect_shifted.map_or(card_rect.max().x - 8.0, |c| c.origin.x - 4.0);

            if item.is_nested && content_left + 13.0 <= content_right {
                let icon_rect = Rect::new(content_left, card_cy - 5.5, 11.0, 11.0);
                let mut frame = outlined(
                    icon_rect,
                    2.0,
                    Token::ACCENT_SOFT,
                    Token::ACCENT,
                    1.2,
                    0.0,
                    text_z,
                );
                frame.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(text_z, opacity);
                out.primitives.push(frame);
                let mut split = surface(
                    Rect::new(icon_rect.origin.x + 5.0, icon_rect.origin.y + 1.5, 1.0, 8.0),
                    0.0,
                    Token::ACCENT,
                    text_z.saturating_add(1),
                );
                split.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(text_z.saturating_add(1), opacity);
                out.primitives.push(split);
                content_left += 15.0;
            }

            if item.dirty && content_left + 8.0 <= content_right {
                let dot_rect = Rect::new(content_left, card_cy - 3.0, 6.0, 6.0);
                let mut dot = surface(dot_rect, 3.0, Token::PRIMARY, text_z);
                dot.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(text_z, opacity);
                out.primitives.push(dot);
                content_left += 10.0;
            }

            if let Some(badge_text) = item
                .badge
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let badge_w = (badge_text.chars().count() as f32 * 6.2 + 10.0).clamp(18.0, 44.0);
                let badge_h = 16.0_f32.min((card_rect.size.y - 8.0).max(12.0));
                if content_right - badge_w >= content_left + 12.0 {
                    let badge_rect = Rect::new(
                        content_right - badge_w,
                        card_rect.origin.y + (card_rect.size.y - badge_h) * 0.5,
                        badge_w,
                        badge_h,
                    );
                    let (badge_bg, badge_fg) = if item.is_nested {
                        (Token::ACCENT_SOFT, Token::ACCENT)
                    } else {
                        (Token::PRIMARY_SOFT, Token::PRIMARY)
                    };
                    let mut badge_prim = surface(badge_rect, badge_h * 0.5, badge_bg, text_z);
                    badge_prim.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(text_z, opacity);
                    out.primitives.push(badge_prim);
                    let shaped = text_ctx.shape_line_ellipsized(
                        badge_text,
                        badge_rect,
                        10.0,
                        600,
                        AlignX::Center,
                        AlignY::Middle,
                    );
                    glyphs(
                        &shaped,
                        badge_fg,
                        text_z.saturating_add(1),
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                    content_right = badge_rect.origin.x - 4.0;
                }
            }

            let (text_token, font_size, font_weight) =
                shell_chrome_text_style(item.active, self.interaction_blocked, chrome_tokens);
            let item_opacity = (opacity * item.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);

            let mut icon_anchor_rect = None;
            if item.icon != WidgetIcon::None
                && content_left + SHELL_CHROME_ICON_SIZE <= content_right
                && card_rect.size.y >= SHELL_CHROME_ICON_SIZE
            {
                let icon_rect = Rect::new(
                    content_left,
                    card_rect.origin.y + (card_rect.size.y - SHELL_CHROME_ICON_SIZE) * 0.5,
                    SHELL_CHROME_ICON_SIZE,
                    SHELL_CHROME_ICON_SIZE,
                );
                push_widget_icon_command_with_opacity(
                    &item.icon,
                    icon_rect,
                    SHELL_CHROME_ICON_SIZE,
                    text_token,
                    item_opacity,
                    self.interaction_blocked,
                    text_z,
                    &mut out.icons,
                );
                icon_anchor_rect = Some(icon_rect);
                content_left += SHELL_CHROME_ICON_SIZE + SHELL_CHROME_ICON_LABEL_GAP;
            }

            if let Some((badge_icon, badge_color)) = item.icon_badge {
                let anchor_rect = icon_anchor_rect.unwrap_or_else(|| {
                    Rect::new(
                        card_rect.origin.x + 6.0,
                        card_rect.origin.y + (card_rect.size.y - 16.0).max(0.0) * 0.5,
                        16.0_f32.min(card_rect.size.x.max(0.0)),
                        16.0_f32.min(card_rect.size.y.max(0.0)),
                    )
                });
                let badge_rect = icon_badge_rect(anchor_rect);
                if badge_rect.width() > 0.0 && badge_rect.height() > 0.0 {
                    let color = badge_color.unwrap_or(text_token);
                    out.icons.push(IconDrawCommand::centered(
                        IconSource::fluent(badge_icon),
                        badge_rect,
                        badge_rect.width(),
                        IconRenderOptions::new(color)
                            .with_accent(Token::ACCENT)
                            .with_opacity(opacity)
                            .with_z(text_z.saturating_add(1)),
                    ));
                }
            }

            let label_rect = Rect::new(
                content_left,
                card_rect.origin.y,
                (content_right - content_left).max(0.0),
                card_rect.size.y,
            );
            if label_rect.size.x > 4.0 {
                let shaped = text_ctx.shape_line_ellipsized(
                    &item.title,
                    label_rect,
                    font_size,
                    font_weight,
                    AlignX::Left,
                    AlignY::Middle,
                );
                glyphs_with_opacity(
                    &shaped,
                    text_token,
                    item_opacity,
                    text_z,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }

            if !self.interaction_blocked {
                out.sub_hits.push(
                    HitRegion::new(card_key, hit_layer, u32::from(card_z), raw_card_rect)
                        .with_cursor(CursorKind::Pointer),
                );
            }
            let tab_label = if item.title.trim().is_empty() {
                format!("Tab {}", index + 1)
            } else {
                item.title.clone()
            };
            out.sub_a11y.push((
                card_key,
                A11yNode::new(Role::Tab, tab_label, card_rect)
                    .clickable()
                    .selected(item.active)
                    .disabled(self.interaction_blocked)
                    .with_position_in_set(index + 1, self.items.len()),
            ));

            if let (Some(raw_close_rect), Some(close_rect)) =
                (strip_layout.close_rects[index], close_rect_shifted)
            {
                let close_key = workspace_tab_close_node(self.group_key, item.slot_id);
                let close_phase = self.node_pointer_phase(close_key);
                let close_token = if self.interaction_blocked {
                    chrome_tokens.text_disabled
                } else if item.active || close_phase != PointerPhase::Idle {
                    chrome_tokens.close_fg
                } else {
                    chrome_tokens.close_fg_inactive
                };
                emit_shell_chrome_close_button_primitives(
                    close_rect,
                    close_phase,
                    self.interaction_blocked,
                    close_token,
                    close_z.saturating_add(1),
                    opacity,
                    &mut out.primitives,
                    &mut out.payloads,
                );

                if !self.interaction_blocked {
                    out.sub_hits.push(
                        HitRegion::new(close_key, hit_layer, u32::from(close_z), raw_close_rect)
                            .with_cursor(CursorKind::Pointer),
                    );
                }
                let close_label = if item.title.trim().is_empty() {
                    format!("Close Tab {}", index + 1)
                } else {
                    format!("Close {}", item.title)
                };
                out.sub_a11y.push((
                    close_key,
                    A11yNode::new(Role::Button, close_label, close_rect)
                        .clickable()
                        .disabled(self.interaction_blocked),
                ));
            }
        }

        if let Some(div_rect) = strip_layout.pinned_divider_rect {
            let div_z = card_z.saturating_add(5);
            let mut div_prim = surface(div_rect, 0.5, Token::DIVIDER, div_z);
            div_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(div_z, opacity);
            out.primitives.push(div_prim);
        }

        if let Some(tl_rect) = strip_layout.tab_list_button_rect {
            let tl_key = workspace_tab_list_node(self.group_key);
            let tl_z = base_z.saturating_add(35);
            let tl_icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
            let tl_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: tl_key,
                rect: tl_rect,
                icon: &tl_icon,
                icon_size: 12.0,
                accessible_name: "Search tabs",
                control: self.action_control_state(tl_key),
                toggled: false,
                z: tl_z,
                hit_layer,
                opacity,
                motion_slot: 0,
                trigger_node: Some(tl_key),
                icon_color: Some(Token::TEXT_PRIMARY),
            });
            if let Some(hit) = tl_out.hit.clone() {
                out.sub_hits.push(hit);
            }
            if let Some(a11y) = tl_out.a11y.clone() {
                out.sub_a11y.push((tl_key, a11y));
            }
            out.append_child_primitives(tl_out);
        }

        if let Some(sl_rect) = strip_layout.scroll_left_button_rect {
            let sl_key = workspace_tab_scroll_left_node(self.group_key);
            let sl_z = base_z.saturating_add(35);
            let sl_icon = WidgetIcon::fluent(FluentIcon::ChevronLeft);
            let mut sl_ctrl = self.action_control_state(sl_key);
            let can_left = strip_layout.can_scroll_left();
            sl_ctrl.disabled = sl_ctrl.disabled || !can_left;
            let sl_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: sl_key,
                rect: sl_rect,
                icon: &sl_icon,
                icon_size: 12.0,
                accessible_name: "Scroll tabs left",
                control: sl_ctrl,
                toggled: false,
                z: sl_z,
                hit_layer,
                opacity: if can_left { opacity } else { opacity * 0.45 },
                motion_slot: 0,
                trigger_node: Some(sl_key),
                icon_color: Some(if can_left {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                }),
            });
            if can_left {
                if let Some(hit) = sl_out.hit.clone() {
                    out.sub_hits.push(hit);
                }
            }
            if let Some(a11y) = sl_out.a11y.clone() {
                out.sub_a11y.push((sl_key, a11y));
            }
            out.append_child_primitives(sl_out);
        }

        if let Some(sr_rect) = strip_layout.scroll_right_button_rect {
            let sr_key = workspace_tab_scroll_right_node(self.group_key);
            let sr_z = base_z.saturating_add(35);
            let sr_icon = WidgetIcon::fluent(FluentIcon::ChevronRight);
            let mut sr_ctrl = self.action_control_state(sr_key);
            let can_right = strip_layout.can_scroll_right();
            sr_ctrl.disabled = sr_ctrl.disabled || !can_right;
            let sr_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: sr_key,
                rect: sr_rect,
                icon: &sr_icon,
                icon_size: 12.0,
                accessible_name: "Scroll tabs right",
                control: sr_ctrl,
                toggled: false,
                z: sr_z,
                hit_layer,
                opacity: if can_right { opacity } else { opacity * 0.45 },
                motion_slot: 0,
                trigger_node: Some(sr_key),
                icon_color: Some(if can_right {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                }),
            });
            if can_right {
                if let Some(hit) = sr_out.hit.clone() {
                    out.sub_hits.push(hit);
                }
            }
            if let Some(a11y) = sr_out.a11y.clone() {
                out.sub_a11y.push((sr_key, a11y));
            }
            out.append_child_primitives(sr_out);
        }

        if let Some(add_rect) = strip_layout.add_button_rect {
            let add_key = workspace_tab_add_node(self.group_key);
            let add_z = base_z.saturating_add(30);
            let add_icon = WidgetIcon::fluent(FluentIcon::Plus);
            let add_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: add_key,
                rect: add_rect,
                icon: &add_icon,
                icon_size: 12.0,
                accessible_name: "New Tab",
                control: self.action_control_state(add_key),
                toggled: false,
                z: add_z,
                hit_layer,
                opacity,
                motion_slot: 2,
                trigger_node: Some(add_key),
                icon_color: Some(Token::TEXT_PRIMARY),
            });
            if let Some(hit) = add_out.hit.clone() {
                out.sub_hits.push(hit);
            }
            if let Some(a11y) = add_out.a11y.clone() {
                out.sub_a11y.push((add_key, a11y));
            }
            out.append_child_primitives(add_out);
        }

        if let Some(drop_rect) = strip_layout.add_dropdown_button_rect {
            let drop_z = base_z.saturating_add(30);
            let div_h = TAB_STRIP_ACTION_DIVIDER_H.min(drop_rect.size.y);
            let div_rect = Rect::new(
                drop_rect.origin.x - TAB_STRIP_ACTION_DIVIDER_GAP - TAB_STRIP_ACTION_DIVIDER_W,
                drop_rect.origin.y + (drop_rect.size.y - div_h) * 0.5,
                TAB_STRIP_ACTION_DIVIDER_W,
                div_h,
            );
            out.primitives
                .push(emit_tab_strip_divider(div_rect, drop_z, opacity));

            let drop_key = workspace_tab_add_dropdown_node(self.group_key);
            let drop_icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
            let drop_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: drop_key,
                rect: drop_rect,
                icon: &drop_icon,
                icon_size: 12.0,
                accessible_name: "New tab options",
                control: self.action_control_state(drop_key),
                toggled: false,
                z: drop_z,
                hit_layer,
                opacity,
                motion_slot: 3,
                trigger_node: Some(drop_key),
                icon_color: Some(Token::TEXT_PRIMARY),
            });
            if let Some(hit) = drop_out.hit.clone() {
                out.sub_hits.push(hit);
            }
            if let Some(a11y) = drop_out.a11y.clone() {
                out.sub_a11y.push((drop_key, a11y));
            }
            out.append_child_primitives(drop_out);
        }

        let mut tab_list_a11y = A11yNode::new(Role::TabList, "Workspace Tabs".to_owned(), rect)
            .disabled(self.interaction_blocked)
            .with_focusable(!self.interaction_blocked)
            .with_size_of_set(self.items.len());
        if let Some(active_item) = self.items.iter().find(|it| it.active) {
            tab_list_a11y = tab_list_a11y.with_active_descendant(workspace_tab_card_node(
                self.group_key,
                active_item.slot_id,
            ));
        }
        out.a11y = Some(tab_list_a11y);
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkspacePaneFrameWidget {
    pub nesting_depth: usize,
    pub focused: bool,
    pub is_split: bool,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
}

impl WorkspacePaneFrameWidget {
    #[must_use]
    pub const fn new(nesting_depth: usize, focused: bool) -> Self {
        Self {
            nesting_depth,
            focused,
            is_split: false,
            z: WORKSPACE_Z_PANE,
            surface_override: None,
        }
    }

    #[must_use]
    pub const fn with_split(mut self, is_split: bool) -> Self {
        self.is_split = is_split;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }
}

impl UiWidget for WorkspacePaneFrameWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(1.0, 1.0)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return out;
        }
        let metrics = NestedFrameMetrics::resolve(self.nesting_depth, 0.0, 0.0);
        if self.is_split || self.nesting_depth > 0 {
            let mut chrome = SurfaceChrome::panel(rect, self.z)
                .with_node(node)
                .with_radius(0.0)
                .with_border_token(metrics.border_token)
                .with_border_width(1.0)
                .with_override_opt(self.surface_override);
            if self.nesting_depth > 0 {
                chrome = chrome.with_fill_token(metrics.surface_token);
            }
            out.surfaces.push(chrome);
        }
        let show_focus_outline = self.focused && (self.is_split || self.nesting_depth > 0);
        let outline_idx = out.primitives.len();
        out.primitives.push(outset_outline(
            rect,
            0.0,
            metrics.focus_border_token,
            1.5,
            0.0,
            if show_focus_outline { 1.0 } else { 0.0 },
            self.z.saturating_add(1),
        ));
        out.record_outset_outline(crate::OutsetOutlineSpec::uniform(
            outline_idx,
            rect,
            0.0,
            crate::OutlineWidthRole::LightFocus,
        ));
        out
    }
}

pub const WORKSPACE_DOCK_PREVIEW_INSET_DP: f32 = 6.0;

pub const WORKSPACE_DOCK_PREVIEW_BORDER_WIDTH_DP: f32 = 2.0;

pub const WORKSPACE_DOCK_PREVIEW_NEST_INNER_INSET_DP: f32 = 2.0;

pub const WORKSPACE_DOCK_PREVIEW_FILL_OPACITY_SCALE: f32 = 0.36;

pub const WORKSPACE_DOCK_PREVIEW_MOTION_SECS: f32 = 0.120;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkspaceDockingPreviewSpec {
    pub rect: Rect,
    pub is_nest: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorkspaceDockingPreviewMotionState {
    from_rect: Option<Rect>,
    current_rect: Option<Rect>,
    target_rect: Option<Rect>,
    rect_elapsed_secs: f32,
    opacity: f32,
    visible_target: bool,
    is_nest: bool,
}

impl WorkspaceDockingPreviewMotionState {
    #[must_use]
    pub const fn resolved_motion(policy: MotionPolicy) -> ResolvedOverlayMotion {
        OverlayMotionKind::Fade.resolve(policy.should_snap_for(MotionCategory::SurfaceFade, false))
    }

    pub fn set_target(
        &mut self,
        target: Option<WorkspaceDockingPreviewSpec>,
        policy: MotionPolicy,
    ) {
        let snap_fade = policy.should_snap_for(MotionCategory::SurfaceFade, false);
        let snap_move = policy.should_snap_for(MotionCategory::Movement, false);
        match target {
            Some(spec) => {
                let target_changed = self.target_rect.is_none_or(|prev| {
                    (prev.origin.x - spec.rect.origin.x).abs() > 0.25
                        || (prev.origin.y - spec.rect.origin.y).abs() > 0.25
                        || (prev.size.x - spec.rect.size.x).abs() > 0.25
                        || (prev.size.y - spec.rect.size.y).abs() > 0.25
                });
                self.is_nest = spec.is_nest;
                self.visible_target = true;
                if snap_move || self.current_rect.is_none() || self.opacity <= 0.001 {
                    self.from_rect = Some(spec.rect);
                    self.current_rect = Some(spec.rect);
                    self.target_rect = Some(spec.rect);
                    self.rect_elapsed_secs = WORKSPACE_DOCK_PREVIEW_MOTION_SECS;
                } else if target_changed {
                    self.from_rect = self.current_rect;
                    self.target_rect = Some(spec.rect);
                    self.rect_elapsed_secs = 0.0;
                }
                if snap_fade {
                    self.opacity = 1.0;
                }
            }
            None => {
                self.visible_target = false;
                if snap_fade {
                    self.opacity = 0.0;
                    self.from_rect = None;
                    self.current_rect = None;
                    self.target_rect = None;
                    self.rect_elapsed_secs = WORKSPACE_DOCK_PREVIEW_MOTION_SECS;
                    self.is_nest = false;
                } else if snap_move {
                    let settled = self.target_rect.or(self.current_rect);
                    self.from_rect = settled;
                    self.current_rect = settled;
                    self.rect_elapsed_secs = WORKSPACE_DOCK_PREVIEW_MOTION_SECS;
                }
            }
        }
    }

    pub fn step(&mut self, dt_secs: f32, policy: MotionPolicy) -> bool {
        let snap_fade = policy.should_snap_for(MotionCategory::SurfaceFade, false);
        let snap_move = policy.should_snap_for(MotionCategory::Movement, false);
        let fade_dt = policy.effective_dt_for(MotionCategory::SurfaceFade, dt_secs);
        let move_dt = policy.effective_dt_for(MotionCategory::Movement, dt_secs);

        if snap_fade {
            if self.visible_target {
                self.opacity = 1.0;
            } else {
                self.opacity = 0.0;
                self.from_rect = None;
                self.current_rect = None;
                self.target_rect = None;
                self.rect_elapsed_secs = WORKSPACE_DOCK_PREVIEW_MOTION_SECS;
                self.is_nest = false;
                return false;
            }
        } else {
            let target_opacity = if self.visible_target { 1.0 } else { 0.0 };
            let alpha_step = fade_dt / WORKSPACE_DOCK_PREVIEW_MOTION_SECS;
            if self.opacity < target_opacity {
                self.opacity = (self.opacity + alpha_step).min(target_opacity);
            } else if self.opacity > target_opacity {
                self.opacity = (self.opacity - alpha_step).max(target_opacity);
            }
        }

        let mut rect_animating = false;
        if snap_move {
            if let Some(target) = self.target_rect {
                self.from_rect = Some(target);
                self.current_rect = Some(target);
                self.rect_elapsed_secs = WORKSPACE_DOCK_PREVIEW_MOTION_SECS;
            }
        } else if let (Some(from), Some(target)) = (self.from_rect, self.target_rect) {
            self.rect_elapsed_secs =
                (self.rect_elapsed_secs + move_dt).min(WORKSPACE_DOCK_PREVIEW_MOTION_SECS);
            let t = (self.rect_elapsed_secs / WORKSPACE_DOCK_PREVIEW_MOTION_SECS).clamp(0.0, 1.0);
            let inv = 1.0 - t;
            let eased = 1.0 - inv * inv * inv;
            self.current_rect = Some(Rect::new(
                from.origin.x + (target.origin.x - from.origin.x) * eased,
                from.origin.y + (target.origin.y - from.origin.y) * eased,
                from.size.x + (target.size.x - from.size.x) * eased,
                from.size.y + (target.size.y - from.size.y) * eased,
            ));
            rect_animating = t < 1.0;
        }

        if !self.visible_target && self.opacity <= 0.001 {
            self.opacity = 0.0;
            self.from_rect = None;
            self.current_rect = None;
            self.target_rect = None;
            self.rect_elapsed_secs = WORKSPACE_DOCK_PREVIEW_MOTION_SECS;
            self.is_nest = false;
            return false;
        }

        let target_opacity = if self.visible_target { 1.0 } else { 0.0 };
        let opacity_animating = !snap_fade && (self.opacity - target_opacity).abs() > 0.001;
        rect_animating || opacity_animating
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.visible_target || self.opacity > 0.001
    }

    #[must_use]
    pub fn active_target_spec(&self) -> Option<WorkspaceDockingPreviewSpec> {
        if !self.visible_target {
            return None;
        }
        let rect = self.target_rect.or(self.current_rect)?;
        Some(WorkspaceDockingPreviewSpec {
            rect,
            is_nest: self.is_nest,
        })
    }

    #[must_use]
    pub fn current_render_state(&self) -> Option<(Rect, bool, f32)> {
        if self.opacity <= 0.001 {
            return None;
        }
        let rect = self.current_rect?;
        Some((rect, self.is_nest, self.opacity.clamp(0.0, 1.0)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkspaceDockingPreviewWidget {
    pub preview_rect: Rect,
    pub is_nest: bool,
    pub opacity: f32,
    pub corner_radius: f32,
    pub motion: OverlayMotionKind,
}

impl WorkspaceDockingPreviewWidget {
    #[must_use]
    pub const fn new(preview_rect: Rect, is_nest: bool, opacity: f32) -> Self {
        Self {
            preview_rect,
            is_nest,
            opacity,
            corner_radius: CornerRole::Overlay.base_radius(),
            motion: OverlayMotionKind::Fade,
        }
    }

    #[must_use]
    pub const fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = corner_radius;
        self
    }
}

impl UiWidget for WorkspaceDockingPreviewWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(1.0, 1.0)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        let opacity = if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if opacity <= 0.001 || rect.size.x <= 0.5 || rect.size.y <= 0.5 {
            return out;
        }
        let clipped = self.preview_rect.intersect(&rect);
        let inset = WORKSPACE_DOCK_PREVIEW_INSET_DP;
        let card_rect = Rect::new(
            clipped.origin.x + inset,
            clipped.origin.y + inset,
            (clipped.size.x - inset * 2.0).max(0.0),
            (clipped.size.y - inset * 2.0).max(0.0),
        );
        if card_rect.size.x <= 2.0 || card_rect.size.y <= 2.0 {
            return out;
        }

        let base_z = WorkspaceZLayer::DockingOverlay.z_base();
        let radius = self
            .corner_radius
            .max(0.0)
            .min(card_rect.size.x * 0.5)
            .min(card_rect.size.y * 0.5);

        let mut fill = surface(card_rect, radius, Token::ACCENT_SOFT, base_z);
        fill.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            base_z,
            (opacity * WORKSPACE_DOCK_PREVIEW_FILL_OPACITY_SCALE).clamp(0.0, 1.0),
        );
        out.primitives.push(fill);

        let stroke_z = base_z.saturating_add(1);
        let mut outer_stroke = outlined(
            card_rect,
            radius,
            Token::NONE,
            Token::ACCENT,
            WORKSPACE_DOCK_PREVIEW_BORDER_WIDTH_DP,
            0.0,
            stroke_z,
        );
        outer_stroke.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(stroke_z, opacity);
        out.primitives.push(outer_stroke);

        if self.is_nest {
            let inner_offset =
                WORKSPACE_DOCK_PREVIEW_BORDER_WIDTH_DP + WORKSPACE_DOCK_PREVIEW_NEST_INNER_INSET_DP;
            let inner_rect = Rect::new(
                card_rect.origin.x + inner_offset,
                card_rect.origin.y + inner_offset,
                (card_rect.size.x - inner_offset * 2.0).max(0.0),
                (card_rect.size.y - inner_offset * 2.0).max(0.0),
            );
            if inner_rect.size.x > 4.0 && inner_rect.size.y > 4.0 {
                let inner_z = base_z.saturating_add(2);
                let inner_radius = (radius - WORKSPACE_DOCK_PREVIEW_NEST_INNER_INSET_DP)
                    .max(2.0)
                    .min(inner_rect.size.x * 0.5)
                    .min(inner_rect.size.y * 0.5);
                let mut inner_stroke = outlined(
                    inner_rect,
                    inner_radius,
                    Token::NONE,
                    Token::ACCENT,
                    1.5,
                    0.0,
                    inner_z,
                );
                inner_stroke.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(inner_z, (opacity * 0.85).clamp(0.0, 1.0));
                out.primitives.push(inner_stroke);
            }
        }

        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkspaceContentOverlayScrim {
    pub scrim_opacity: f32,
}

impl Default for WorkspaceContentOverlayScrim {
    fn default() -> Self {
        Self {
            scrim_opacity: 0.55,
        }
    }
}

impl UiWidget for WorkspaceContentOverlayScrim {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(1.0, 1.0)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = { matches!(event, WidgetInputEvent::PointerDown { .. }) };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return out;
        }
        let z = WorkspaceZLayer::WindowContentOverlay.z_base();
        let mut bg = surface(rect, 0.0, Token::SCRIM, z);
        bg.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(z, self.scrim_opacity.clamp(0.0, 1.0));
        out.primitives.push(bg);
        out.hit = Some(HitRegion::new(
            node,
            WorkspaceZLayer::WindowContentOverlay.hit_layer(),
            u32::from(z),
            rect,
        ));
        out.a11y = Some(
            A11yNode::new(Role::Dialog, "Window Content Overlay".to_owned(), rect).with_modal(true),
        );
        out
    }
}

pub const COLOR_GROUP_EDITOR_POPOVER_WIDTH: f32 = 248.0;

pub const COLOR_GROUP_EDITOR_POPOVER_HEIGHT: f32 = 268.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorGroupEditorAction {
    NewTabInGroup,
    Ungroup,
    CloseGroupTabs,
    MoveGroupToNewWindow,
    DeleteGroup,
}

impl ColorGroupEditorAction {
    #[must_use]
    pub const fn all() -> [Self; 5] {
        [
            Self::NewTabInGroup,
            Self::Ungroup,
            Self::CloseGroupTabs,
            Self::MoveGroupToNewWindow,
            Self::DeleteGroup,
        ]
    }

    #[must_use]
    pub const fn node_key(self, base_key: u64) -> u64 {
        match self {
            Self::NewTabInGroup => workspace_color_group_editor_new_tab_node(base_key),
            Self::Ungroup => workspace_color_group_editor_ungroup_node(base_key),
            Self::CloseGroupTabs => workspace_color_group_editor_close_group_node(base_key),
            Self::MoveGroupToNewWindow => {
                workspace_color_group_editor_move_to_new_window_node(base_key)
            }
            Self::DeleteGroup => workspace_color_group_editor_delete_group_node(base_key),
        }
    }

    #[must_use]
    pub const fn from_node_key(base_key: u64, node_key: u64) -> Option<Self> {
        if node_key == workspace_color_group_editor_new_tab_node(base_key) {
            Some(Self::NewTabInGroup)
        } else if node_key == workspace_color_group_editor_ungroup_node(base_key) {
            Some(Self::Ungroup)
        } else if node_key == workspace_color_group_editor_close_group_node(base_key) {
            Some(Self::CloseGroupTabs)
        } else if node_key == workspace_color_group_editor_move_to_new_window_node(base_key) {
            Some(Self::MoveGroupToNewWindow)
        } else if node_key == workspace_color_group_editor_delete_group_node(base_key) {
            Some(Self::DeleteGroup)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NewTabInGroup => "New tab in group",
            Self::Ungroup => "Ungroup",
            Self::CloseGroupTabs => "Close group tabs",
            Self::MoveGroupToNewWindow => "Move group to new window",
            Self::DeleteGroup => "Delete group",
        }
    }

    #[must_use]
    pub const fn icon(self) -> FluentIcon {
        match self {
            Self::NewTabInGroup => FluentIcon::Plus,
            Self::Ungroup => FluentIcon::Ungroup,
            Self::CloseGroupTabs => FluentIcon::Close,
            Self::MoveGroupToNewWindow => FluentIcon::ExternalLink,
            Self::DeleteGroup => FluentIcon::Delete,
        }
    }
}

#[must_use]
pub const fn workspace_color_group_editor_overlay_node(base_key: u64) -> u64 {
    base_key ^ 0x4347_454F_0000_0001u64
}

#[must_use]
pub const fn workspace_color_group_editor_input_node(base_key: u64) -> u64 {
    base_key ^ 0x4347_4549_0000_0002u64
}

#[must_use]
pub const fn workspace_color_group_editor_swatch_node(base_key: u64, index: usize) -> u64 {
    base_key ^ 0x4347_4553_0000_0000u64 ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15u64)
}

#[must_use]
pub const fn workspace_color_group_editor_ungroup_node(base_key: u64) -> u64 {
    base_key ^ 0x4347_4555_0000_0003u64
}

#[must_use]
pub const fn workspace_color_group_editor_close_group_node(base_key: u64) -> u64 {
    base_key ^ 0x4347_4543_0000_0004u64
}

#[must_use]
pub const fn workspace_color_group_editor_new_tab_node(base_key: u64) -> u64 {
    base_key ^ 0x4347_454E_0000_0005u64
}

#[must_use]
pub const fn workspace_color_group_editor_move_to_new_window_node(base_key: u64) -> u64 {
    base_key ^ 0x4347_454D_0000_0006u64
}

#[must_use]
pub const fn workspace_color_group_editor_delete_group_node(base_key: u64) -> u64 {
    base_key ^ 0x4347_4544_0000_0007u64
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorGroupEditorPopoverGeometry {
    pub bounds: Rect,
    pub input_rect: Rect,
    pub swatch_rects: [Rect; WORKSPACE_COLOR_GROUP_PALETTE_LEN],
    pub divider_rect: Rect,
    pub new_tab_rect: Rect,
    pub ungroup_rect: Rect,
    pub close_group_rect: Rect,
    pub move_to_new_window_rect: Rect,
    pub delete_divider_rect: Rect,
    pub delete_group_rect: Rect,
}

impl ColorGroupEditorPopoverGeometry {
    #[must_use]
    pub const fn action_rect(&self, action: ColorGroupEditorAction) -> Rect {
        match action {
            ColorGroupEditorAction::NewTabInGroup => self.new_tab_rect,
            ColorGroupEditorAction::Ungroup => self.ungroup_rect,
            ColorGroupEditorAction::CloseGroupTabs => self.close_group_rect,
            ColorGroupEditorAction::MoveGroupToNewWindow => self.move_to_new_window_rect,
            ColorGroupEditorAction::DeleteGroup => self.delete_group_rect,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorGroupEditorPopoverWidget {
    pub base_key: u64,
    pub anchor_rect: Rect,
    pub viewport: Rect,
    pub title_draft: String,
    pub selected_color_index: usize,
    pub dark_mode: bool,
}

impl ColorGroupEditorPopoverWidget {
    #[must_use]
    pub fn new(
        base_key: u64,
        anchor_rect: Rect,
        viewport: Rect,
        title_draft: impl Into<String>,
        selected_color_index: usize,
        dark_mode: bool,
    ) -> Self {
        Self {
            base_key,
            anchor_rect,
            viewport,
            title_draft: title_draft.into(),
            selected_color_index: selected_color_index % WORKSPACE_COLOR_GROUP_PALETTE_LEN,
            dark_mode,
        }
    }

    #[must_use]
    pub fn compute_geometry(&self) -> ColorGroupEditorPopoverGeometry {
        let w = COLOR_GROUP_EDITOR_POPOVER_WIDTH;
        let h = COLOR_GROUP_EDITOR_POPOVER_HEIGHT;
        let max_x = (self.viewport.max().x - w - 6.0).max(self.viewport.origin.x + 6.0);
        let max_y = (self.viewport.max().y - h - 6.0).max(self.viewport.origin.y + 6.0);
        let x = self
            .anchor_rect
            .origin
            .x
            .clamp(self.viewport.origin.x + 6.0, max_x);
        let preferred_y = self.anchor_rect.max().y + 6.0;
        let y = if preferred_y + h <= self.viewport.max().y - 6.0 {
            preferred_y
        } else {
            (self.anchor_rect.origin.y - h - 6.0).clamp(self.viewport.origin.y + 6.0, max_y)
        };
        let bounds = Rect::new(x, y, w, h);
        let pad = 12.0;
        let inner_w = w - pad * 2.0;
        let input_rect = Rect::new(bounds.origin.x + pad, bounds.origin.y + pad, inner_w, 30.0);

        let swatch_y = input_rect.max().y + 12.0;
        let swatch_size = 20.0;
        let swatch_gap =
            ((inner_w - swatch_size * WORKSPACE_COLOR_GROUP_PALETTE_LEN as f32) / 8.0).max(4.0);
        let mut swatch_rects = [Rect::ZERO; WORKSPACE_COLOR_GROUP_PALETTE_LEN];
        for (i, slot) in swatch_rects.iter_mut().enumerate() {
            let sx = bounds.origin.x + pad + i as f32 * (swatch_size + swatch_gap);
            *slot = Rect::new(sx, swatch_y, swatch_size, swatch_size);
        }

        let divider_rect = Rect::new(
            bounds.origin.x + pad,
            swatch_y + swatch_size + 12.0,
            inner_w,
            1.0,
        );
        let row_x = bounds.origin.x + 8.0;
        let row_w = w - 16.0;
        let row_h = 30.0;
        let new_tab_rect = Rect::new(row_x, divider_rect.max().y + 6.0, row_w, row_h);
        let ungroup_rect = Rect::new(row_x, new_tab_rect.max().y + 2.0, row_w, row_h);
        let close_group_rect = Rect::new(row_x, ungroup_rect.max().y + 2.0, row_w, row_h);
        let move_to_new_window_rect =
            Rect::new(row_x, close_group_rect.max().y + 2.0, row_w, row_h);
        let delete_divider_rect = Rect::new(
            bounds.origin.x + pad,
            move_to_new_window_rect.max().y + 5.0,
            inner_w,
            1.0,
        );
        let delete_group_rect = Rect::new(row_x, delete_divider_rect.max().y + 5.0, row_w, row_h);

        ColorGroupEditorPopoverGeometry {
            bounds,
            input_rect,
            swatch_rects,
            divider_rect,
            new_tab_rect,
            ungroup_rect,
            close_group_rect,
            move_to_new_window_rect,
            delete_divider_rect,
            delete_group_rect,
        }
    }
}

impl UiWidget for ColorGroupEditorPopoverWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            COLOR_GROUP_EDITOR_POPOVER_WIDTH,
            COLOR_GROUP_EDITOR_POPOVER_HEIGHT,
        )
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        _rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let geom = self.compute_geometry();
        let overlay_key = workspace_color_group_editor_overlay_node(self.base_key);
        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        let mut icons = Vec::new();
        let mut hits = Vec::new();
        let mut a11y = Vec::new();
        let mut focus_order = Vec::new();

        hits.push(HitRegion::new(
            overlay_key,
            HitLayer::TransientPopup,
            0,
            geom.bounds,
        ));
        let shadow_rect = Rect::new(
            geom.bounds.origin.x,
            geom.bounds.origin.y + 3.0,
            geom.bounds.size.x,
            geom.bounds.size.y,
        );
        primitives.push(rgba_surface(shadow_rect, 8.0, [0, 0, 0, 22], 0, 1.0));
        primitives.push(outlined(
            geom.bounds,
            8.0,
            Token::NONE,
            Token::DIVIDER,
            1.0,
            0.0,
            1,
        ));

        let input_key = workspace_color_group_editor_input_node(self.base_key);
        primitives.push(outlined(
            geom.input_rect,
            6.0,
            Token::SURFACE_SUNKEN,
            Token::ACCENT,
            1.5,
            0.0,
            1,
        ));
        let display_title = if self.title_draft.is_empty() {
            "Name this group"
        } else {
            self.title_draft.as_str()
        };
        let title_token = if self.title_draft.is_empty() {
            Token::TEXT_SECONDARY
        } else {
            Token::TEXT_PRIMARY
        };
        let text_r = Rect::new(
            geom.input_rect.origin.x + 8.0,
            geom.input_rect.origin.y,
            (geom.input_rect.size.x - 16.0).max(4.0),
            geom.input_rect.size.y,
        );
        let shaped = text_ctx.shape_line_ellipsized(
            display_title,
            text_r,
            12.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        glyphs(&shaped, title_token, 2, &mut primitives, &mut payloads);
        hits.push(
            HitRegion::new(
                input_key,
                unbound_input::HitLayer::TransientPopup,
                2,
                geom.input_rect,
            )
            .with_cursor(CursorKind::Text),
        );
        focus_order.push(input_key);
        a11y.push((
            input_key,
            A11yNode::new(Role::TextInput, "Group Name".to_owned(), geom.input_rect)
                .with_value(self.title_draft.clone())
                .with_placeholder("Group Name")
                .with_focusable(true)
                .with_actions(A11yActions::from_iter([
                    A11yAction::Click,
                    A11yAction::Focus,
                    A11yAction::SetValue,
                ])),
        ));

        for (idx, &swatch_r) in geom.swatch_rects.iter().enumerate() {
            let rgba = workspace_color_group_preset_rgba(idx, self.dark_mode);
            let sw_key = workspace_color_group_editor_swatch_node(self.base_key, idx);
            if idx == self.selected_color_index {
                primitives.push(outlined(
                    swatch_r,
                    swatch_r.size.x * 0.5,
                    Token::OVERLAY_BG,
                    Token::TEXT_PRIMARY,
                    1.5,
                    0.0,
                    2,
                ));
                let ring_inset = 3.5;
                let inner_size = (swatch_r.size.x - ring_inset * 2.0).max(4.0);
                let inner_r = Rect::new(
                    swatch_r.origin.x + ring_inset,
                    swatch_r.origin.y + ring_inset,
                    inner_size,
                    inner_size,
                );
                primitives.push(rgba_surface(inner_r, inner_size * 0.5, rgba, 3, 1.0));
            } else {
                primitives.push(rgba_surface(swatch_r, swatch_r.size.x * 0.5, rgba, 1, 1.0));
            }
            hits.push(
                HitRegion::new(sw_key, unbound_input::HitLayer::TransientPopup, 3, swatch_r)
                    .with_cursor(CursorKind::Pointer),
            );
            focus_order.push(sw_key);
            a11y.push((
                sw_key,
                A11yNode::new(
                    Role::Button,
                    workspace_color_group_preset_name(idx).to_owned(),
                    swatch_r,
                )
                .clickable()
                .selected(idx == self.selected_color_index)
                .with_position_in_set(idx + 1, geom.swatch_rects.len()),
            ));
        }

        primitives.push(surface(geom.divider_rect, 0.0, Token::DIVIDER, 1));
        primitives.push(surface(geom.delete_divider_rect, 0.0, Token::DIVIDER, 1));
        for action in ColorGroupEditorAction::all() {
            let action_key = action.node_key(self.base_key);
            let action_rect = geom.action_rect(action);
            let color = if action == ColorGroupEditorAction::DeleteGroup {
                Token::ERROR
            } else {
                Token::TEXT_PRIMARY
            };
            let icon_r = Rect::new(
                action_rect.origin.x + 8.0,
                action_rect.origin.y + (action_rect.size.y - 14.0) * 0.5,
                14.0,
                14.0,
            );
            icons.push(IconDrawCommand::centered(
                IconSource::fluent(action.icon()),
                icon_r,
                14.0,
                IconRenderOptions::new(color).with_z(2),
            ));
            let lbl_r = Rect::new(
                action_rect.origin.x + 28.0,
                action_rect.origin.y,
                (action_rect.size.x - 36.0).max(4.0),
                action_rect.size.y,
            );
            let shaped_lbl = text_ctx.shape_line_ellipsized(
                action.label(),
                lbl_r,
                12.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            glyphs(&shaped_lbl, color, 2, &mut primitives, &mut payloads);
            hits.push(
                HitRegion::new(
                    action_key,
                    unbound_input::HitLayer::TransientPopup,
                    2,
                    action_rect,
                )
                .with_cursor(CursorKind::Pointer),
            );
            focus_order.push(action_key);
            a11y.push((
                action_key,
                A11yNode::new(Role::Button, action.label().to_owned(), action_rect).clickable(),
            ));
        }

        let mut overlay = OverlaySurface::popover(overlay_key, geom.bounds);
        overlay.primitives = primitives;
        overlay.payloads = payloads;
        overlay.icons = icons;
        overlay.hits = hits.into();
        overlay.a11y = a11y.into();
        overlay.begin_focus_scope(FocusScope::new(ScopeId::from_raw(overlay_key)));
        for key in focus_order {
            let mut focus_node = FocusNode::new(FocusId::new(key));
            if key == input_key {
                let cursor_area = [
                    geom.input_rect.origin.x + 8.0,
                    geom.input_rect.origin.y + 4.0,
                    2.0,
                    (geom.input_rect.size.y - 8.0).max(12.0),
                ];
                focus_node = focus_node
                    .with_text_input(TextInputMode::active_with_cursor_area(true, cursor_area));
            }
            overlay.push_focus_node(focus_node);
        }
        overlay.end_focus_scope();
        overlay.surface_chrome = Some(
            SurfaceChrome::overlay(geom.bounds, 0)
                .with_node(overlay_key)
                .with_radius(8.0)
                .with_elevation(OverlayElevationTier::Flyout),
        );

        let mut out = WidgetOutput::default();
        out.overlays.push(overlay);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn z_layers_are_strictly_monotonic() {
        for pair in WorkspaceZLayer::ALL.windows(2) {
            assert!(
                pair[0].z_base() < pair[1].z_base(),
                "{:?} ({}) must be below {:?} ({})",
                pair[0],
                pair[0].z_base(),
                pair[1],
                pair[1].z_base()
            );
        }
        assert!(WorkspaceZLayer::WindowContentOverlay.blocks_workspace_interaction());
        assert!(WorkspaceZLayer::ModalPopup.blocks_workspace_interaction());
        assert!(!WorkspaceZLayer::WorkspacePane.blocks_workspace_interaction());
        assert!(!WorkspaceZLayer::TitleBarControls.blocks_workspace_interaction());
    }

    #[test]
    fn fused_title_bar_hotzones_are_strictly_complementary() {
        let items = vec![
            WorkspaceTabVisualItem {
                slot_id: 1,
                title: "Alpha".to_owned(),
                active: true,
                pinned: false,
                closable: true,
                is_nested: false,
                dirty: false,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            },
            WorkspaceTabVisualItem {
                slot_id: 2,
                title: "Beta".to_owned(),
                active: false,
                pinned: false,
                closable: true,
                is_nested: false,
                dirty: false,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            },
        ];
        let layout = compute_fused_title_bar_layout(
            Rect::new(0.0, 0.0, 1000.0, TITLE_BAR_FUSED_HEIGHT),
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
        );

        assert!(layout.tab_strip.occupied_right_x <= layout.drag_strip_rect.origin.x + 1e-4);
        assert!(layout.drag_strip_rect.max().x <= layout.caption_buttons_rect.origin.x + 1e-4);
        assert!(layout.drag_strip_rect.width() >= TITLE_BAR_MIN_DRAG_WIDTH);
        for card in &layout.tab_strip.tab_rects {
            assert!(card.intersect(&layout.drag_strip_rect).is_empty());
            assert!(card.intersect(&layout.caption_buttons_rect).is_empty());
        }

        let close_rect = layout.tab_strip.close_rects[0].expect("close rect");
        assert_eq!(
            layout.tab_strip.hit_test(&items, close_rect.center()),
            Some(WorkspaceTabStripHit::CloseButton {
                index: 0,
                slot_id: 1
            })
        );
    }

    #[test]
    fn chrome_collapse_follows_700ms_dwell_500ms_fade_and_forced_expand_rules() {
        let mut state = ChromeCollapseState::default();
        let base_input = ChromeCollapseInput {
            allow_chrome_collapse: true,
            is_split: false,
            drag_docking_active: false,
            popup_open: false,
            pointer_pos: Some(Vec2::new(300.0, 200.0)),
            full_bar_height: TITLE_BAR_FUSED_HEIGHT,
        };

        state.advance(16.0, base_input);
        assert_eq!(state.phase(), ChromeCollapsePhase::Holding);
        assert!((state.opacity() - 1.0).abs() < 1e-5);

        state.advance(600.0, base_input);
        assert_eq!(state.phase(), ChromeCollapsePhase::Holding);
        assert!((state.opacity() - 1.0).abs() < 1e-5);

        state.advance(350.0, base_input);
        assert_eq!(state.phase(), ChromeCollapsePhase::FadingOut);
        assert!((state.opacity() - 0.5).abs() < 0.02);

        state.advance(250.0, base_input);
        assert_eq!(state.phase(), ChromeCollapsePhase::Collapsed);
        assert!((state.opacity() - 0.0).abs() < 1e-5);

        let edge_hover = ChromeCollapseInput {
            pointer_pos: Some(Vec2::new(300.0, 3.0)),
            ..base_input
        };
        state.advance(160.0, edge_hover);
        assert_eq!(state.phase(), ChromeCollapsePhase::Expanded);
        assert!((state.opacity() - 1.0).abs() < 1e-5);

        state.advance(16.0, base_input);
        state.advance(1300.0, base_input);
        assert!(state.is_collapsed());

        state.advance(
            16.0,
            ChromeCollapseInput {
                drag_docking_active: true,
                ..base_input
            },
        );
        assert_eq!(state.phase(), ChromeCollapsePhase::Expanded);

        state.advance(16.0, base_input);
        state.advance(1300.0, base_input);
        assert!(state.is_collapsed());

        state.advance(
            16.0,
            ChromeCollapseInput {
                is_split: true,
                ..base_input
            },
        );
        assert_eq!(state.phase(), ChromeCollapsePhase::Expanded);
    }

    #[test]
    fn narrow_strip_clamps_tab_width_and_enables_overflow_scroll() {
        let items: Vec<WorkspaceTabVisualItem> = (1..=6)
            .map(|id| WorkspaceTabVisualItem {
                slot_id: id,
                title: format!("Tab {id}"),
                active: id == 1,
                pinned: false,
                closable: true,
                is_nested: false,
                dirty: false,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            })
            .collect();
        let layout = WorkspaceTabStripLayout::compute(
            Rect::new(0.0, 0.0, 320.0, 36.0),
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            false,
            true,
        );
        assert!((layout.effective_tab_width - WORKSPACE_TAB_MIN_WIDTH).abs() < 1e-4);
        assert!(layout.is_overflowing);
        assert!(layout.tab_list_button_rect.is_some());
        assert!(layout.scroll_left_button_rect.is_some());
        assert!(layout.scroll_right_button_rect.is_some());
        assert!(!layout.can_scroll_left());
        assert!(layout.can_scroll_right());
        assert!(layout.max_scroll_x > 0.0);
        let step_r = layout.step_scroll_right();
        assert!(step_r > 0.0 && step_r <= layout.max_scroll_x);
        let scrolled = layout.apply_wheel_scroll(Vec2::new(0.0, -3.0));
        assert!(scrolled > 0.0 && scrolled <= layout.max_scroll_x);
    }

    #[test]
    fn nested_frame_metrics_cascade_top_inset_and_depth_tokens() {
        let d0 = NestedFrameMetrics::resolve(0, 0.0, TITLE_BAR_FUSED_HEIGHT);
        let d1 = NestedFrameMetrics::resolve(1, d0.child_top_inset, 36.0);
        let d2 = NestedFrameMetrics::resolve(2, d1.child_top_inset, 36.0);
        assert!((d0.child_top_inset - 48.0).abs() < 1e-4);
        assert!((d1.inherited_top_inset - 48.0).abs() < 1e-4);
        assert!((d1.child_top_inset - 84.0).abs() < 1e-4);
        assert!((d2.inherited_top_inset - 84.0).abs() < 1e-4);
        assert_ne!(d0.surface_token, d1.surface_token);
        assert_ne!(d1.surface_token, d2.surface_token);
        assert_ne!(d1.border_token, d2.border_token);
    }

    #[test]
    fn pinned_tabs_use_compact_width_and_emit_divider_before_regular_tabs() {
        let items = vec![
            WorkspaceTabVisualItem {
                slot_id: 1,
                title: "Pin A".to_owned(),
                active: false,
                pinned: true,
                closable: false,
                is_nested: false,
                dirty: true,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            },
            WorkspaceTabVisualItem {
                slot_id: 2,
                title: "Pin B".to_owned(),
                active: false,
                pinned: true,
                closable: false,
                is_nested: false,
                dirty: false,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            },
            WorkspaceTabVisualItem {
                slot_id: 3,
                title: "Main".to_owned(),
                active: true,
                pinned: false,
                closable: true,
                is_nested: true,
                dirty: false,
                badge: Some("3".to_owned()),
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            },
        ];
        let layout = WorkspaceTabStripLayout::compute(
            Rect::new(0.0, 0.0, 600.0, 36.0),
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            false,
            true,
        );
        assert!((layout.tab_rects[0].size.x - estimate_pinned_tab_width(&items[0])).abs() < 1e-4);
        assert!((layout.tab_rects[1].size.x - estimate_pinned_tab_width(&items[1])).abs() < 1e-4);
        assert!(layout.tab_rects[2].size.x >= WORKSPACE_TAB_MIN_WIDTH);
        assert!(layout.close_rects[0].is_none());
        assert!(layout.close_rects[1].is_none());
        assert!(layout.close_rects[2].is_some());

        let divider = layout
            .pinned_divider_rect
            .expect("divider between last pinned and first regular tab");
        assert!(divider.origin.x >= layout.tab_rects[1].max().x);
        assert!(divider.max().x <= layout.tab_rects[2].origin.x);
    }

    #[test]
    fn pinned_tab_and_color_group_header_support_cjk_widths_without_truncation() {
        let icon_only = WorkspaceTabVisualItem {
            slot_id: 1,
            title: "   ".to_owned(),
            active: false,
            pinned: true,
            closable: false,
            is_nested: false,
            dirty: false,
            badge: None,
            color_group: None,
            opacity: 1.0,
            icon: WidgetIcon::fluent(unbound_icons::FluentIcon::Home),
            icon_badge: None,
            border_highlight: None,
        };
        let cjk_pinned = WorkspaceTabVisualItem {
            slot_id: 2,
            title: "启动台".to_owned(),
            active: true,
            pinned: true,
            closable: false,
            is_nested: false,
            dirty: false,
            badge: None,
            color_group: None,
            opacity: 1.0,
            icon: WidgetIcon::fluent(unbound_icons::FluentIcon::Home),
            icon_badge: None,
            border_highlight: None,
        };
        let items = vec![
            icon_only,
            cjk_pinned,
            WorkspaceTabVisualItem::new(3, "Main"),
        ];
        let layout = WorkspaceTabStripLayout::compute(
            Rect::new(0.0, 0.0, 720.0, 36.0),
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            false,
            true,
        );
        assert!((layout.tab_rects[0].size.x - WORKSPACE_PINNED_TAB_WIDTH).abs() < 1e-4);
        let cjk_w = layout.tab_rects[1].size.x;
        let required_cjk_w = SHELL_CHROME_ICON_LEFT_INSET
            + SHELL_CHROME_ICON_SIZE
            + SHELL_CHROME_ICON_LABEL_GAP
            + 3.0 * 13.5
            + 8.0;
        assert!(
            cjk_w >= required_cjk_w && cjk_w <= WORKSPACE_PINNED_TAB_MAX_WIDTH,
            "expected CJK pinned tab width in [{required_cjk_w}, {WORKSPACE_PINNED_TAB_MAX_WIDTH}], got {cjk_w}"
        );

        let work_expanded = estimate_color_group_header_width("工作台", false, 2);
        let debug_expanded = estimate_color_group_header_width("调试会话", false, 2);
        let debug_collapsed = estimate_color_group_header_width("调试会话", true, 2);
        assert!(work_expanded >= 3.0 * 13.5 + 24.0);
        assert!(debug_expanded >= 4.0 * 13.5 + 24.0);
        assert!(debug_collapsed >= 4.0 * 13.5 + 36.0);
        assert!(debug_collapsed <= WORKSPACE_COLOR_GROUP_HEADER_MAX_WIDTH);
    }

    #[test]
    fn close_and_pin_glyph_helpers_emit_geometric_strokes() {
        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        emit_tab_close_glyph(
            Rect::new(100.0, 6.0, 24.0, 24.0),
            Token::TEXT_PRIMARY,
            241,
            1.0,
            &mut primitives,
            &mut payloads,
        );
        assert_eq!(primitives.len(), 2);
        assert_eq!(payloads.len(), 2);

        emit_tab_pin_glyph(
            12.0,
            18.0,
            Token::PRIMARY,
            230,
            1.0,
            &mut primitives,
            &mut payloads,
        );
        assert_eq!(primitives.len(), 5);
        assert_eq!(payloads.len(), 3);
    }

    #[test]
    fn format_unnamed_nested_title_handles_multi_single_and_unnamed_cases() {
        assert_eq!(format_unnamed_nested_title(Some("Editor"), 3), "Editor +2");
        assert_eq!(
            WorkspaceTabStripWidget::format_unnamed_nested_title(Some("  Editor  "), 1),
            "Editor"
        );
        assert_eq!(format_unnamed_nested_title(None, 4), "Workbench · 4");
        assert_eq!(format_unnamed_nested_title(Some("   "), 2), "Workbench · 2");
    }

    #[test]
    fn color_group_header_layout_collapse_and_hit_testing() {
        let group_expanded = WorkspaceTabColorGroupTag {
            color_group_id: 10,
            title: "Docs".to_owned(),
            rgba: [0x00, 0x67, 0xC0, 0xFF],
            collapsed: false,
        };
        let expanded_items = vec![
            WorkspaceTabVisualItem::new(1, "Intro").with_color_group(Some(group_expanded.clone())),
            {
                let mut active_member =
                    WorkspaceTabVisualItem::new(2, "API").with_color_group(Some(group_expanded));
                active_member.active = true;
                active_member
            },
            WorkspaceTabVisualItem::new(3, "Loose"),
        ];

        let expanded_layout = WorkspaceTabStripLayout::compute(
            Rect::new(0.0, 0.0, 720.0, 36.0),
            &expanded_items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            false,
            true,
        );
        assert_eq!(expanded_layout.color_group_headers.len(), 1);
        let header = &expanded_layout.color_group_headers[0];
        assert_eq!(header.color_group_id, 10);
        assert!(!header.collapsed);
        assert!(header.contains_active);
        assert_eq!(header.member_count, 2);
        assert_eq!(header.first_item_index, 0);
        assert!(header.rect.size.x >= WORKSPACE_COLOR_GROUP_HEADER_MIN_WIDTH);
        assert!(expanded_layout.tab_rects[0].origin.x >= header.rect.max().x);
        assert!(expanded_layout.tab_rects[0].size.x >= WORKSPACE_TAB_MIN_WIDTH);
        assert!(expanded_layout.tab_rects[1].size.x >= WORKSPACE_TAB_MIN_WIDTH);
        assert!(expanded_layout.tab_rects[2].size.x >= WORKSPACE_TAB_MIN_WIDTH);
        assert_eq!(
            expanded_layout.hit_test(&expanded_items, header.rect.center()),
            Some(WorkspaceTabStripHit::ColorGroupHeader { color_group_id: 10 })
        );
        assert_eq!(
            expanded_layout.hit_test(&expanded_items, expanded_layout.tab_rects[0].center()),
            Some(WorkspaceTabStripHit::TabCard {
                index: 0,
                slot_id: 1,
            })
        );

        let group_collapsed = WorkspaceTabColorGroupTag {
            color_group_id: 10,
            title: "Docs".to_owned(),
            rgba: [0x00, 0x67, 0xC0, 0xFF],
            collapsed: true,
        };
        let collapsed_items = vec![
            WorkspaceTabVisualItem::new(1, "Intro").with_color_group(Some(group_collapsed.clone())),
            {
                let mut active_member =
                    WorkspaceTabVisualItem::new(2, "API").with_color_group(Some(group_collapsed));
                active_member.active = true;
                active_member
            },
            WorkspaceTabVisualItem::new(3, "Loose"),
        ];
        let collapsed_layout = WorkspaceTabStripLayout::compute(
            Rect::new(0.0, 0.0, 720.0, 36.0),
            &collapsed_items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            false,
            true,
        );
        assert_eq!(collapsed_layout.color_group_headers.len(), 1);
        let c_header = &collapsed_layout.color_group_headers[0];
        assert!(c_header.collapsed);
        assert!(c_header.contains_active);
        assert_eq!(c_header.member_count, 2);
        assert!((collapsed_layout.tab_rects[0].size.x).abs() < 1e-5);
        assert!((collapsed_layout.tab_rects[1].size.x).abs() < 1e-5);
        assert!(collapsed_layout.close_rects[0].is_none());
        assert!(collapsed_layout.close_rects[1].is_none());
        assert!(collapsed_layout.tab_rects[2].size.x >= WORKSPACE_TAB_MIN_WIDTH);
        assert!(
            (collapsed_layout.tab_rects[2].origin.x
                - (c_header.rect.max().x + WORKSPACE_COLOR_GROUP_HEADER_GAP))
                .abs()
                < 1e-3
        );
        assert_eq!(
            collapsed_layout.hit_test(&collapsed_items, c_header.rect.center()),
            Some(WorkspaceTabStripHit::ColorGroupHeader { color_group_id: 10 })
        );
        assert_eq!(
            collapsed_layout.hit_test(&collapsed_items, collapsed_layout.tab_rects[2].center()),
            Some(WorkspaceTabStripHit::TabCard {
                index: 2,
                slot_id: 3,
            })
        );
        assert_ne!(
            workspace_color_group_header_node(42, 10),
            workspace_tab_card_node(42, 10)
        );
    }

    #[test]
    fn workspace_tab_border_highlight_propagates_to_card_primitive() {
        let item =
            WorkspaceTabVisualItem::new(9, "Focus").with_border_highlight(Some(Token::PRIMARY));
        assert_eq!(item.border_highlight, Some(Token::PRIMARY));

        let widget = WorkspaceTabStripWidget::embedded(77, vec![item]);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(
            0,
            Rect::new(0.0, 0.0, 600.0, 40.0),
            ControlState::default(),
            &(),
            &mut ctx,
        );
        assert!(out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.border_token_or_tex == u32::from(Token::PRIMARY.raw())
        }));
    }

    #[test]
    fn workspace_pane_frame_emits_panel_surface_chrome_and_honors_override() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let frame = WorkspacePaneFrameWidget::new(0, true).with_split(true);
        let out = frame.emit_laid_out(
            80,
            Rect::new(0.0, 0.0, 480.0, 320.0),
            ControlState::default(),
            &(),
            &mut ctx,
        );
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.surfaces[0].role, crate::SurfaceRole::Panel);

        let mut acrylic = crate::SceneCollector::new(0);
        acrylic.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        acrylic.push(80, out);
        assert_eq!(acrylic.backdrops.len(), 1);
        assert_eq!(
            acrylic.backdrops[0].preset,
            unbound_theme::AcrylicPreset::Pane
        );

        let locked =
            frame.with_surface_override(SurfaceOverride::Style(crate::SurfaceStyle::Solid));
        let locked_out = locked.emit_laid_out(
            81,
            Rect::new(0.0, 0.0, 480.0, 320.0),
            ControlState::default(),
            &(),
            &mut ctx,
        );
        let mut locked_col = crate::SceneCollector::new(0);
        locked_col
            .set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        locked_col.push(81, locked_out);
        assert!(locked_col.backdrops.is_empty());
        assert_eq!(locked_col.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn horizontal_expanded_color_group_emits_continuous_2px_bar_and_high_contrast_pill() {
        let dark_blue = workspace_color_group_preset_rgba(0, true);
        let light_blue = workspace_color_group_preset_rgba(0, false);
        assert_eq!(
            workspace_color_group_contrast_fg(dark_blue),
            [0x14, 0x14, 0x14, 0xFF]
        );
        assert_eq!(
            workspace_color_group_contrast_fg(light_blue),
            [0xFF, 0xFF, 0xFF, 0xFF]
        );

        let cg = WorkspaceTabColorGroupTag {
            color_group_id: 7,
            title: "Work".to_owned(),
            rgba: dark_blue,
            collapsed: false,
        };
        let items = vec![
            WorkspaceTabVisualItem::new(1, "Alpha").with_color_group(Some(cg.clone())),
            WorkspaceTabVisualItem::new(2, "Beta").with_color_group(Some(cg)),
            WorkspaceTabVisualItem::new(3, "Solo"),
        ];
        let bounds = Rect::new(0.0, 0.0, 720.0, 36.0);
        let layout = WorkspaceTabStripLayout::compute(
            bounds,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            false,
            true,
        );
        assert_eq!(layout.color_group_bars.len(), 1);
        let (bar_rect, bar_rgba) = layout.color_group_bars[0];
        assert_eq!(bar_rgba, dark_blue);
        assert!((bar_rect.size.y - WORKSPACE_COLOR_GROUP_BAR_HEIGHT).abs() < 0.01);
        let header_x = layout.color_group_headers[0].rect.origin.x;
        let last_member_right = layout.tab_rects[1].max().x;
        assert!((bar_rect.origin.x - header_x).abs() < 0.5);
        assert!((bar_rect.max().x - last_member_right).abs() < 0.5);

        let mut widget = WorkspaceTabStripWidget::embedded(77, items);
        widget.group_merge_preview = Some(WorkspaceGroupMergePreview {
            dragged_slot_id: 2,
            target_slot_id: 3,
            rgba: light_blue,
        });
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(77, bounds, ControlState::default(), &(), &mut ctx);
        let packed_blue = pack_rgba8(light_blue);
        let preview_prims: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.border_token_or_tex == packed_blue)
            .collect();
        assert_eq!(
            preview_prims.len(),
            2,
            "dual-tab group_merge_preview must emit 2px outline for both dragged and target tabs"
        );
        let r2 = layout.tab_rects[1];
        let r3 = layout.tab_rects[2];
        assert!(
            preview_prims
                .iter()
                .any(|p| (p.local_pos[0] - r2.origin.x).abs() < 0.5)
        );
        assert!(
            preview_prims
                .iter()
                .any(|p| (p.local_pos[0] - r3.origin.x).abs() < 0.5)
        );
    }

    #[test]
    fn color_group_preset_rgba_delegates_to_tab_group_color_presets() {
        for (idx, preset) in TabGroupColor::presets().iter().enumerate() {
            assert_eq!(
                workspace_color_group_preset_rgba(idx, false),
                preset.rgba(false)
            );
            assert_eq!(
                workspace_color_group_preset_rgba(idx, true),
                preset.rgba(true)
            );
        }
    }

    #[test]
    fn color_group_editor_popover_emits_9_swatches_and_actions() {
        let widget = ColorGroupEditorPopoverWidget::new(
            55,
            Rect::new(40.0, 60.0, 100.0, 28.0),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            "Docs",
            2,
            true,
        );
        let geom = widget.compute_geometry();
        assert_eq!(geom.swatch_rects.len(), WORKSPACE_COLOR_GROUP_PALETTE_LEN);
        assert!(geom.new_tab_rect.origin.y > geom.divider_rect.max().y);
        assert!(geom.ungroup_rect.origin.y > geom.new_tab_rect.max().y);
        assert!(geom.close_group_rect.origin.y > geom.ungroup_rect.max().y);
        assert!(geom.move_to_new_window_rect.origin.y > geom.close_group_rect.max().y);
        assert!(geom.delete_divider_rect.origin.y > geom.move_to_new_window_rect.max().y);
        assert!(geom.delete_group_rect.origin.y > geom.delete_divider_rect.max().y);
        assert!(geom.delete_group_rect.max().y <= geom.bounds.max().y);

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(55, geom.bounds, ControlState::default(), &(), &mut ctx);
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        assert!(ov.backdrop.is_none());
        let chrome = ov
            .surface_chrome
            .expect("WorkspaceColorGroupEditor must emit SurfaceChrome::overlay");
        assert_eq!(chrome.role, crate::surface_chrome::SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );
        assert!(
            ov.hits
                .iter()
                .any(|h| h.node == workspace_color_group_editor_input_node(55))
        );
        assert!(
            ov.hits
                .iter()
                .any(|h| h.node == workspace_color_group_editor_swatch_node(55, 8))
        );
        for action in ColorGroupEditorAction::all() {
            let key = action.node_key(55);
            assert_eq!(ColorGroupEditorAction::from_node_key(55, key), Some(action));
            assert!(ov.hits.iter().any(|h| h.node == key));
            assert!(
                ov.a11y
                    .iter()
                    .any(|(nid, node)| *nid == key && node.label == action.label())
            );
        }
        let selected_r = geom.swatch_rects[2];
        let outer_ring = ov.primitives.iter().find(|p| {
            (p.local_pos[0] - selected_r.origin.x).abs() < 0.01
                && (p.local_pos[1] - selected_r.origin.y).abs() < 0.01
                && p.fill_token_or_uv == u32::from(Token::OVERLAY_BG.raw())
                && p.border_token_or_tex == u32::from(Token::TEXT_PRIMARY.raw())
        });
        assert!(
            outer_ring.is_some(),
            "selected swatch must emit Edge double-ring outer contrast ring with OVERLAY_BG gap"
        );
        let packed_selected_rgba = pack_rgba8(workspace_color_group_preset_rgba(2, true));
        let inner_dot = ov.primitives.iter().find(|p| {
            p.fill_token_or_uv == packed_selected_rgba
                && p.size[0] < selected_r.size.x
                && p.size[0] > 6.0
        });
        assert!(
            inner_dot.is_some(),
            "selected swatch must emit inset inner filled color circle"
        );
        assert_eq!(
            ov.icons.len(),
            5,
            "all 5 Edge group menu actions must emit monochrome FluentIcon commands"
        );
    }

    #[test]
    fn focused_workspace_pane_frame_keeps_static_border_and_emits_outset_outline() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let rect = Rect::new(10.0, 20.0, 320.0, 180.0);
        let idle = WorkspacePaneFrameWidget::new(0, false)
            .with_split(true)
            .emit_laid_out(61, rect, ControlState::default(), &(), &mut ctx);
        let focused = WorkspacePaneFrameWidget::new(0, true)
            .with_split(true)
            .emit_laid_out(62, rect, ControlState::default(), &(), &mut ctx);
        let metrics = NestedFrameMetrics::resolve(0, 0.0, 0.0);

        assert_eq!(idle.surfaces[0].border_width_override, Some(1.0));
        assert_eq!(focused.surfaces[0].border_width_override, Some(1.0));
        assert_eq!(idle.surfaces[0].border_override, Some(metrics.border_token));
        assert_eq!(
            focused.surfaces[0].border_override,
            Some(metrics.border_token)
        );
        assert_eq!(idle.primitives.len(), focused.primitives.len());

        let outline = focused.primitives[0];
        assert_eq!(outline.prim_type(), PrimType::Stroke);
        assert_eq!(
            outline.border_token_or_tex,
            u32::from(metrics.focus_border_token.raw())
        );
        assert_eq!(outline.border_width, unbound_math::f16::f32_to_f16(1.5));
        assert!((outline.opacity() - 1.0).abs() < 0.01);
        assert!((outline.local_pos[0] - (rect.origin.x - 1.5)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (rect.origin.y - 1.5)).abs() < 1e-3);
        assert!((outline.size[0] - (rect.size.x + 3.0)).abs() < 1e-3);
        assert!((outline.size[1] - (rect.size.y + 3.0)).abs() < 1e-3);
        assert_eq!(outline.corner_radii, [0; 4]);
        assert_eq!(idle.primitives[0].opacity(), 0.0);
    }

    #[test]
    fn single_pane_depth_zero_skips_panel_surface_and_keeps_focus_outline() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let rect = Rect::new(0.0, 0.0, 640.0, 480.0);

        let single_out = WorkspacePaneFrameWidget::new(0, true).emit_laid_out(
            90,
            rect,
            ControlState::default(),
            &(),
            &mut ctx,
        );
        assert!(single_out.surfaces.is_empty());
        assert_eq!(single_out.primitives.len(), 1);
        assert_eq!(single_out.primitives[0].prim_type(), PrimType::Stroke);
        assert_eq!(single_out.primitives[0].opacity(), 0.0);

        let nested_focused = WorkspacePaneFrameWidget::new(1, true).emit_laid_out(
            92,
            rect,
            ControlState::default(),
            &(),
            &mut ctx,
        );
        assert_eq!(nested_focused.primitives.len(), 1);
        assert!((nested_focused.primitives[0].opacity() - 1.0).abs() < 0.01);

        let mut single_col = crate::SceneCollector::new(0);
        single_col
            .set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        single_col.push(90, single_out);
        assert!(single_col.backdrops.is_empty());

        let nested_out = WorkspacePaneFrameWidget::new(1, false).emit_laid_out(
            91,
            rect,
            ControlState::default(),
            &(),
            &mut ctx,
        );
        let nested_metrics = NestedFrameMetrics::resolve(1, 0.0, 0.0);
        assert_eq!(nested_out.surfaces.len(), 1);
        assert_eq!(nested_out.surfaces[0].role, crate::SurfaceRole::Panel);
        assert_eq!(
            nested_out.surfaces[0].fill_override,
            Some(nested_metrics.surface_token)
        );
        assert_eq!(nested_out.surfaces[0].border_width_override, Some(1.0));
        assert_eq!(
            nested_out.surfaces[0].border_override,
            Some(nested_metrics.border_token)
        );
    }

    #[test]
    fn narrow_pane_fixed_mode_locks_width_clamps_ultra_narrow_and_preserves_pinned() {
        let items = vec![
            WorkspaceTabVisualItem {
                slot_id: 1,
                title: "Pinned".to_owned(),
                active: false,
                pinned: true,
                closable: false,
                is_nested: false,
                dirty: false,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            },
            WorkspaceTabVisualItem::new(2, "Editor A"),
            WorkspaceTabVisualItem::new(3, "Editor B"),
            WorkspaceTabVisualItem::new(4, "Editor C"),
        ];
        let fixed_sizing = TabSizingSettings {
            mode: TabWidthModePreference::Fixed,
            fixed_width: 140.0,
            ..TabSizingSettings::default()
        };

        let layout = WorkspaceTabStripLayout::compute(
            Rect::new(0.0, 0.0, 360.0, 36.0),
            &items,
            0.0,
            fixed_sizing,
            true,
            false,
            false,
            true,
        );
        assert!(layout.is_overflowing);
        assert!(layout.tab_list_button_rect.is_some());
        assert!(layout.scroll_left_button_rect.is_some());
        assert!(layout.scroll_right_button_rect.is_some());
        assert!((layout.effective_tab_width - 140.0).abs() < 1e-4);
        assert!((layout.tab_rects[0].size.x - estimate_pinned_tab_width(&items[0])).abs() < 1e-4);
        assert!((layout.tab_rects[1].size.x - 140.0).abs() < 1e-4);
        assert!(layout.max_scroll_x > 0.0);

        let ultra_narrow = WorkspaceTabStripLayout::compute(
            Rect::new(0.0, 0.0, 200.0, 36.0),
            &items,
            0.0,
            fixed_sizing,
            true,
            false,
            false,
            true,
        );
        assert!(ultra_narrow.is_overflowing);
        assert!(
            (ultra_narrow.effective_tab_width - ultra_narrow.viewport_rect.size.x).abs() < 1e-4
        );
        assert!(
            (ultra_narrow.tab_rects[0].size.x - estimate_pinned_tab_width(&items[0])).abs() < 1e-4
        );
    }

    #[test]
    fn docking_preview_widget_emits_fluent2_semantic_tokens_and_nest_double_stroke() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let half_right = Rect::new(400.0, 36.0, 400.0, 564.0);

        let split_widget = WorkspaceDockingPreviewWidget::new(half_right, false, 1.0);
        let split_out =
            split_widget.emit_laid_out(1, viewport, ControlState::default(), &(), &mut ctx);
        assert!(split_out.hit.is_none());
        assert_eq!(split_out.primitives.len(), 2);
        assert_eq!(
            split_out.primitives[0].fill_token_or_uv,
            u32::from(Token::ACCENT_SOFT.raw())
        );
        assert_eq!(
            split_out.primitives[0].depth_u16(),
            WorkspaceZLayer::DockingOverlay.z_base()
        );
        assert_eq!(
            split_out.primitives[1].border_token_or_tex,
            u32::from(Token::ACCENT.raw())
        );
        assert_eq!(
            split_out.primitives[1].depth_u16(),
            WorkspaceZLayer::DockingOverlay.z_base() + 1
        );

        let nest_widget = WorkspaceDockingPreviewWidget::new(half_right, true, 1.0);
        let nest_out =
            nest_widget.emit_laid_out(2, viewport, ControlState::default(), &(), &mut ctx);
        assert_eq!(nest_out.primitives.len(), 3);
        assert_eq!(
            nest_out.primitives[2].border_token_or_tex,
            u32::from(Token::ACCENT.raw())
        );
        assert_eq!(
            nest_out.primitives[2].depth_u16(),
            WorkspaceZLayer::DockingOverlay.z_base() + 2
        );
    }

    #[test]
    fn docking_preview_motion_interpolates_120ms_and_respects_motion_policy() {
        use unbound_anim::CategoryMotionPolicy;

        let left = Rect::new(0.0, 36.0, 400.0, 564.0);
        let right = Rect::new(400.0, 36.0, 400.0, 564.0);
        let normal = MotionPolicy::normal();
        let reduced_policy = MotionPolicy::reduced();
        let no_movement = normal.with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let no_fade = normal.with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );

        let mut motion = WorkspaceDockingPreviewMotionState::default();
        motion.set_target(
            Some(WorkspaceDockingPreviewSpec {
                rect: left,
                is_nest: false,
            }),
            normal,
        );
        assert!(!motion.step(0.120, normal));
        let (r0, _, a0) = motion
            .current_render_state()
            .expect("visible after fade in");
        assert!((a0 - 1.0).abs() < 1e-4);
        assert!((r0.origin.x - 0.0).abs() < 1e-4);

        motion.set_target(
            Some(WorkspaceDockingPreviewSpec {
                rect: right,
                is_nest: true,
            }),
            normal,
        );
        assert!(motion.step(0.060, normal));
        let (mid, is_nest, _) = motion.current_render_state().expect("mid interpolation");
        assert!(is_nest);
        assert!(mid.origin.x > 200.0 && mid.origin.x < 400.0);
        assert!(!motion.step(0.060, normal));
        let (end, _, _) = motion.current_render_state().expect("settled");
        assert!((end.origin.x - 400.0).abs() < 1e-3);

        let mut move_off = WorkspaceDockingPreviewMotionState::default();
        move_off.set_target(
            Some(WorkspaceDockingPreviewSpec {
                rect: left,
                is_nest: false,
            }),
            no_movement,
        );
        assert!(move_off.step(0.060, no_movement));
        let (mf_rect, _, mf_alpha) = move_off.current_render_state().expect("fading in");
        assert!((mf_alpha - 0.5).abs() < 1e-3);
        assert!((mf_rect.origin.x - 0.0).abs() < 1e-4);
        move_off.set_target(
            Some(WorkspaceDockingPreviewSpec {
                rect: right,
                is_nest: true,
            }),
            no_movement,
        );
        let (mf_switch, _, _) = move_off
            .current_render_state()
            .expect("movement snapped immediately");
        assert!((mf_switch.origin.x - 400.0).abs() < 1e-4);

        let mut fade_off = WorkspaceDockingPreviewMotionState::default();
        assert_eq!(
            WorkspaceDockingPreviewMotionState::resolved_motion(no_fade).effective_kind,
            OverlayMotionKind::None
        );
        fade_off.set_target(
            Some(WorkspaceDockingPreviewSpec {
                rect: left,
                is_nest: false,
            }),
            no_fade,
        );
        let (fo_rect, _, fo_alpha) = fade_off.current_render_state().expect("instant opacity");
        assert!((fo_alpha - 1.0).abs() < 1e-4);
        assert!((fo_rect.origin.x - 0.0).abs() < 1e-4);
        fade_off.set_target(
            Some(WorkspaceDockingPreviewSpec {
                rect: right,
                is_nest: false,
            }),
            no_fade,
        );
        assert!(fade_off.step(0.060, no_fade));
        let (fo_mid, _, fo_mid_alpha) = fade_off.current_render_state().expect("still moving");
        assert!((fo_mid_alpha - 1.0).abs() < 1e-4);
        assert!(fo_mid.origin.x > 200.0 && fo_mid.origin.x < 400.0);
        fade_off.set_target(None, no_fade);
        assert!(fade_off.current_render_state().is_none());

        let mut reduced = WorkspaceDockingPreviewMotionState::default();
        assert_eq!(
            WorkspaceDockingPreviewMotionState::resolved_motion(reduced_policy).effective_kind,
            OverlayMotionKind::None
        );
        reduced.set_target(
            Some(WorkspaceDockingPreviewSpec {
                rect: left,
                is_nest: false,
            }),
            reduced_policy,
        );
        let (snap_l, _, snap_a) = reduced.current_render_state().expect("instant show");
        assert!((snap_a - 1.0).abs() < 1e-4);
        assert!((snap_l.origin.x - 0.0).abs() < 1e-4);
        reduced.set_target(
            Some(WorkspaceDockingPreviewSpec {
                rect: right,
                is_nest: true,
            }),
            reduced_policy,
        );
        let (snap_r, snap_nest, _) = reduced.current_render_state().expect("instant switch");
        assert!(snap_nest);
        assert!((snap_r.origin.x - 400.0).abs() < 1e-4);
        reduced.set_target(None, reduced_policy);
        assert!(reduced.current_render_state().is_none());
    }

    #[test]
    fn color_group_editor_surface_chrome_responds_to_four_surface_states_and_inactive_tab_uses_surface()
     {
        use crate::SceneCollector;
        use crate::surface_chrome::{SurfaceContext, SurfaceRole, SurfaceStyle};
        use unbound_theme::ThemeKind;

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut active_tab = WorkspaceTabVisualItem::new(1, "Active");
        active_tab.active = true;
        let tab_strip = WorkspaceTabStripWidget::embedded(
            77,
            vec![active_tab, WorkspaceTabVisualItem::new(2, "Inactive")],
        );
        let strip_out = tab_strip.emit_laid_out(
            77,
            Rect::new(0.0, 0.0, 480.0, 34.0),
            ControlState::default(),
            &(),
            &mut ctx,
        );
        assert!(
            strip_out
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::CHROME_SURFACE.raw())),
            "active tab card must use shared ShellChrome Token::CHROME_SURFACE"
        );
        assert!(
            strip_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::NONE.raw())),
            "inactive tab card must remain transparent Token::NONE"
        );
        assert!(
            strip_out
                .primitives
                .iter()
                .all(|p| p.fill_token_or_uv != u32::from(Token::SURFACE_RAISED.raw())),
            "inactive tab card must not use guarded Token::SURFACE_RAISED"
        );

        let widget = ColorGroupEditorPopoverWidget::new(
            56,
            Rect::new(40.0, 60.0, 100.0, 28.0),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            "Docs",
            2,
            true,
        );
        let geom = widget.compute_geometry();
        let out = widget.emit_laid_out(56, geom.bounds, ControlState::default(), &(), &mut ctx);
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        assert!(ov.backdrop.is_none());
        let chrome = ov
            .surface_chrome
            .expect("ColorGroupEditorPopover must emit SurfaceChrome::overlay");
        assert_eq!(chrome.role, SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );

        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(56, out.clone());
        assert_eq!(acrylic.backdrops.len(), 1);
        assert!(acrylic.primitives[0].opacity() < 1.0);
        assert!(acrylic.primitives[0].shadow_blur > 0);

        let mut solid = SceneCollector::default();
        solid.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Solid,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        solid.push(56, out.clone());
        assert!(solid.backdrops.is_empty());
        assert_eq!(solid.primitives[0].opacity(), 1.0);
        assert!(solid.primitives[0].shadow_blur > 0);

        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(56, out.clone());
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        let mut hc = SceneCollector::default();
        hc.set_surface_context(SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        hc.push(56, out);
        assert!(hc.backdrops.is_empty());
        assert_eq!(hc.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn horizontal_add_dropdown_reserves_width_keeps_zero_drag_overlap_and_hits() {
        let items = vec![
            WorkspaceTabVisualItem::new(1, "Alpha"),
            WorkspaceTabVisualItem::new(2, "Beta"),
        ];
        let bar_rect = Rect::new(0.0, 0.0, 1000.0, TITLE_BAR_FUSED_HEIGHT);
        let without = compute_fused_title_bar_layout(
            bar_rect,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
        );
        let with = compute_fused_title_bar_layout(
            bar_rect,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            true,
            true,
            0.0,
            138.0,
        );

        assert!(without.tab_strip.add_dropdown_button_rect.is_none());
        let add_r = with
            .tab_strip
            .add_button_rect
            .expect("add button rect must exist");
        let drop_r = with
            .tab_strip
            .add_dropdown_button_rect
            .expect("add dropdown button rect must exist");
        let divider_span = TAB_STRIP_ACTION_DIVIDER_GAP * 2.0 + TAB_STRIP_ACTION_DIVIDER_W;
        assert!((drop_r.origin.x - (add_r.max().x + divider_span)).abs() < 1e-4);
        assert!((drop_r.size.x - WORKSPACE_ADD_DROPDOWN_WIDTH).abs() < 1e-4);
        assert!(
            (with.tab_strip.occupied_right_x
                - (without.tab_strip.occupied_right_x
                    + divider_span
                    + WORKSPACE_ADD_DROPDOWN_WIDTH))
                .abs()
                < 1e-4
        );

        let tab_occupied = Rect::new(
            with.tab_strip.bounds.origin.x,
            bar_rect.origin.y,
            with.tab_strip.occupied_right_x - with.tab_strip.bounds.origin.x,
            bar_rect.size.y,
        );
        assert_eq!(tab_occupied.intersect(&with.drag_strip_rect).area(), 0.0);
        assert_eq!(drop_r.intersect(&with.drag_strip_rect).area(), 0.0);
        assert_eq!(
            with.drag_strip_rect
                .intersect(&with.caption_buttons_rect)
                .area(),
            0.0
        );

        let center = Vec2::new(
            drop_r.origin.x + drop_r.size.x * 0.5,
            drop_r.origin.y + drop_r.size.y * 0.5,
        );
        assert_eq!(
            with.tab_strip.hit_test(&items, center),
            Some(WorkspaceTabStripHit::AddDropdownButton)
        );
    }

    #[test]
    fn horizontal_add_dropdown_emits_4px_radii_chevron_down_and_24_state_stable_shape() {
        use crate::tab_strip_actions::TAB_STRIP_ACTION_RADIUS;
        use unbound_text::{GlyphCache, TextEngine};

        let group_key = 0x5544_3322u64;
        let drop_key = workspace_tab_add_dropdown_node(group_key);
        let add_key = workspace_tab_add_node(group_key);
        assert_ne!(drop_key, add_key);
        assert_ne!(drop_key, workspace_tab_overflow_node(group_key));

        let items = vec![WorkspaceTabVisualItem::new(1, "Editor")];
        let rect = Rect::new(0.0, 0.0, 640.0, TITLE_BAR_FUSED_HEIGHT);
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut fused_prim_counts = Vec::new();
        for blocked in [false, true] {
            for focused in [None, Some(drop_key)] {
                for (hovered, pressed) in [
                    (None, None),
                    (Some(drop_key), None),
                    (Some(drop_key), Some(drop_key)),
                ] {
                    let mut widget =
                        WorkspaceTabStripWidget::fused(group_key, items.clone(), 138.0, 99)
                            .with_add_dropdown(true)
                            .with_action_pointer_state(hovered, pressed, focused);
                    widget.interaction_blocked = blocked;
                    let out =
                        widget.emit_laid_out(1, rect, ControlState::default(), &(), &mut text_ctx);
                    fused_prim_counts.push(out.primitives.len());
                    if !blocked {
                        assert!(
                            out.sub_hits.iter().any(|h| h.node == drop_key),
                            "add dropdown hit region must bind workspace_tab_add_dropdown_node"
                        );
                    }
                    assert!(
                        out.icons.iter().any(|ic| {
                            matches!(
                                ic.source,
                                IconSource::Fluent {
                                    icon: FluentIcon::ChevronDown,
                                    ..
                                }
                            )
                        }),
                        "add dropdown must render monochrome FluentIcon::ChevronDown"
                    );
                    let drop_bg = out
                        .primitives
                        .iter()
                        .rfind(|p| (p.size[0] - WORKSPACE_ADD_DROPDOWN_WIDTH).abs() < 0.01)
                        .expect("dropdown background primitive");
                    assert_eq!(drop_bg.radii(), [TAB_STRIP_ACTION_RADIUS; 4]);
                }
            }
        }
        assert!(
            fused_prim_counts.windows(2).all(|w| w[0] == w[1]),
            "horizontal add dropdown must maintain stable primitive count across states: {fused_prim_counts:?}"
        );
    }

    #[test]
    fn fused_layout_enforces_shell_left_inset_when_left_reserved_is_zero() {
        let items = vec![
            WorkspaceTabVisualItem::new(1, "Alpha"),
            WorkspaceTabVisualItem::new(2, "Beta"),
        ];
        let bar = Rect::new(0.0, 0.0, 960.0, TITLE_BAR_FUSED_HEIGHT);
        let no_pill = compute_fused_title_bar_layout(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
        );
        assert!(
            (no_pill.tab_strip.bounds.origin.x - 4.0).abs() < 1e-4,
            "fused layout with left tab list button must reserve 4.0px left inset"
        );
        let list_btn = no_pill
            .tab_strip
            .tab_list_button_rect
            .expect("left-end tab list button");
        assert!((list_btn.origin.x - 4.0).abs() < 1e-4);
        assert!(
            (no_pill.tab_strip.tab_rects[0].origin.x
                - (4.0 + WORKSPACE_TAB_LIST_BUTTON_WIDTH + WORKSPACE_STRIP_BUTTON_GAP))
                .abs()
                < 1e-4
        );
        assert!((no_pill.tab_strip.tab_rects[0].origin.y - 10.0).abs() < 1e-4);
        assert!((no_pill.tab_strip.tab_rects[0].size.y - 38.0).abs() < 1e-4);

        let no_dropdown = compute_fused_title_bar_layout(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            false,
            0.0,
            138.0,
        );
        assert!(
            (no_dropdown.tab_strip.bounds.origin.x - SHELL_CHROME_LEFT_INSET).abs() < 1e-4,
            "fused layout without left tab list button must preserve SHELL_CHROME_LEFT_INSET (8.0)"
        );

        let with_pill = compute_fused_title_bar_layout(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            120.0,
            138.0,
        );
        assert!((with_pill.tab_strip.bounds.origin.x - 120.0).abs() < 1e-4);
    }

    #[test]
    fn workspace_tab_strip_consumes_shared_shell_chrome_visuals_icons_and_pointer_states() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut active = WorkspaceTabVisualItem::new(1, "Editor");
        active.active = true;
        active.icon = WidgetIcon::fluent(FluentIcon::Documents);
        let mut second = WorkspaceTabVisualItem::new(2, "Console");
        second.icon = WidgetIcon::fluent(FluentIcon::Terminal);
        let third = WorkspaceTabVisualItem::new(3, "Logs");
        let items = vec![active, second, third];

        let group_key = 0x7788u64;
        let second_card_key = workspace_tab_card_node(group_key, 2);
        let second_close_key = workspace_tab_close_node(group_key, 2);
        let bar_rect = Rect::new(0.0, 0.0, 960.0, TITLE_BAR_FUSED_HEIGHT);

        let idle_out = WorkspaceTabStripWidget::fused(group_key, items.clone(), 138.0, 99)
            .emit_laid_out(1, bar_rect, ControlState::default(), &(), &mut ctx);
        let hover_card_out = WorkspaceTabStripWidget::fused(group_key, items.clone(), 138.0, 99)
            .with_pointer_state(Some(second_card_key), None, None)
            .emit_laid_out(1, bar_rect, ControlState::default(), &(), &mut ctx);
        let press_card_out = WorkspaceTabStripWidget::fused(group_key, items.clone(), 138.0, 99)
            .with_pointer_state(Some(second_card_key), Some(second_card_key), None)
            .emit_laid_out(1, bar_rect, ControlState::default(), &(), &mut ctx);
        let hover_close_out = WorkspaceTabStripWidget::fused(group_key, items.clone(), 138.0, 99)
            .with_pointer_state(Some(second_close_key), None, None)
            .emit_laid_out(1, bar_rect, ControlState::default(), &(), &mut ctx);
        let press_close_out = WorkspaceTabStripWidget::fused(group_key, items.clone(), 138.0, 99)
            .with_pointer_state(Some(second_close_key), Some(second_close_key), None)
            .emit_laid_out(1, bar_rect, ControlState::default(), &(), &mut ctx);

        let expected_prims = idle_out.primitives.len();
        assert_eq!(hover_card_out.primitives.len(), expected_prims);
        assert_eq!(press_card_out.primitives.len(), expected_prims);
        assert_eq!(hover_close_out.primitives.len(), expected_prims);
        assert_eq!(press_close_out.primitives.len(), expected_prims);

        assert_eq!(
            idle_out.primitives[0].fill_token_or_uv,
            u32::from(Token::HEADER_BG.raw())
        );
        let active_card = idle_out
            .primitives
            .iter()
            .find(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::CHROME_SURFACE.raw())
            })
            .expect("active fused tab must use CHROME_SURFACE");
        assert_eq!(active_card.radii(), [8.0, 8.0, 0.0, 0.0]);
        assert_eq!(
            active_card.border_token_or_tex,
            u32::from(Token::NONE.raw())
        );

        let visible_flares = idle_out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::ConcaveCorner && p.opacity() > 0.5)
            .count();
        assert_eq!(
            visible_flares, 2,
            "only active tab emits 2 visible concave flares"
        );

        let visible_dividers = idle_out
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Line
                    && p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
                    && p.opacity() > 0.5
                    && (p.size[0] - 1.0).abs() < 0.01
                    && (p.size[1] - 16.0).abs() < 0.01
            })
            .count();
        assert_eq!(visible_dividers, 1);

        assert!(idle_out.icons.iter().any(|ic| matches!(
            ic.source,
            IconSource::Fluent {
                icon: FluentIcon::Documents,
                ..
            }
        )));
        assert!(idle_out.icons.iter().any(|ic| matches!(
            ic.source,
            IconSource::Fluent {
                icon: FluentIcon::Terminal,
                ..
            }
        )));

        assert!(hover_card_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::NAV_HOVER.raw())
        }));
        assert!(press_card_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::PRESSED.raw())
        }));

        assert!(hover_close_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::HOVER.raw())
                && p.radii() == [4.0; 4]
        }));
        assert!(
            hover_close_out
                .primitives
                .iter()
                .all(|p| { p.fill_token_or_uv != u32::from(Token::NAV_HOVER.raw()) })
        );
        assert!(press_close_out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::PRESSED.raw())
                && p.radii() == [4.0; 4]
                && (p.size[0] - TAB_CLOSE_HIT_SIZE).abs() < 0.01
        }));

        let card_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == second_card_key)
            .expect("tab card hit");
        let close_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == second_close_key)
            .expect("tab close hit");
        assert!(close_hit.z > card_hit.z);

        let embedded_rect = Rect::new(0.0, 0.0, 640.0, 36.0);
        let embedded_out = WorkspaceTabStripWidget::embedded(group_key, items).emit_laid_out(
            2,
            embedded_rect,
            ControlState::default(),
            &(),
            &mut ctx,
        );
        assert_eq!(
            embedded_out.primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_SUNKEN.raw())
        );
        let embedded_active = embedded_out
            .primitives
            .iter()
            .find(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::CHROME_SURFACE.raw())
            })
            .expect("embedded active tab must use CHROME_SURFACE");
        assert!((embedded_active.local_pos[1] - 4.0).abs() < 1e-4);
        assert!((embedded_active.size[1] - 32.0).abs() < 1e-4);
    }

    #[test]
    fn tab_strip_layout_computes_exact_active_reveal_scroll_x() {
        let make_items = |active_idx: usize| -> Vec<WorkspaceTabVisualItem> {
            (0..16)
                .map(|i| {
                    let mut item = WorkspaceTabVisualItem::new((i + 1) as u64, format!("Tab {i}"));
                    item.active = i == active_idx;
                    item
                })
                .collect()
        };
        let bounds = Rect::new(0.0, 0.0, 640.0, 36.0);
        let sizing = TabSizingSettings::default();

        let items_right = make_items(12);
        let initial = WorkspaceTabStripLayout::compute(
            bounds,
            &items_right,
            0.0,
            sizing,
            true,
            false,
            false,
            true,
        );
        assert!(initial.is_overflowing);
        assert_eq!(initial.tab_rects[12].size.x, 0.0);
        assert!(initial.active_reveal_scroll_x > 0.0);
        let revealed_right = WorkspaceTabStripLayout::compute(
            bounds,
            &items_right,
            initial.active_reveal_scroll_x,
            sizing,
            true,
            false,
            false,
            true,
        );
        assert!(
            (revealed_right.tab_rects[12].size.x - revealed_right.effective_tab_width).abs() < 0.5
        );

        let items_left = make_items(0);
        let back_left = WorkspaceTabStripLayout::compute(
            bounds,
            &items_left,
            initial.active_reveal_scroll_x,
            sizing,
            true,
            false,
            false,
            true,
        );
        assert_eq!(back_left.active_reveal_scroll_x, 0.0);
        let revealed_left = WorkspaceTabStripLayout::compute(
            bounds,
            &items_left,
            back_left.active_reveal_scroll_x,
            sizing,
            true,
            false,
            false,
            true,
        );
        assert!(
            (revealed_left.tab_rects[0].size.x - revealed_left.effective_tab_width).abs() < 0.5
        );
    }

    #[test]
    fn fused_title_bar_inline_slot_docks_without_overlap_or_tab_feedback() {
        let items = vec![
            WorkspaceTabVisualItem {
                slot_id: 1,
                title: "This PC".to_owned(),
                active: false,
                pinned: false,
                closable: true,
                is_nested: false,
                dirty: false,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            },
            WorkspaceTabVisualItem {
                slot_id: 2,
                title: "Settings".to_owned(),
                active: true,
                pinned: false,
                closable: true,
                is_nested: false,
                dirty: false,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            },
        ];
        let bar = Rect::new(0.0, 0.0, 1280.0, TITLE_BAR_FUSED_HEIGHT);
        let spec = TitleBarInlineSlotSpec::new(180.0, 240.0)
            .with_enter_buffer(24.0)
            .with_horizontal_gap(12.0)
            .with_right_reserved_width(120.0);

        let without = compute_fused_title_bar_layout(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
        );
        let with_slot = compute_fused_title_bar_layout_with_inline_slot(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
            Some(spec),
        );

        assert_eq!(without.tab_strip, with_slot.tab_strip);

        let slot = with_slot
            .inline_slot_rect
            .expect("slot should dock on wide bar");
        assert!((slot.width() - 240.0).abs() < 1e-4);
        assert!(with_slot.drag_strip_rect.width() >= TITLE_BAR_MIN_DRAG_WIDTH);
        assert!(with_slot.tab_strip.occupied_right_x <= with_slot.drag_strip_rect.origin.x + 1e-4);
        assert!(with_slot.drag_strip_rect.max().x <= slot.origin.x + 1e-4);
        assert!(slot.max().x <= with_slot.caption_buttons_rect.origin.x - 120.0 + 1e-4);
        assert!(with_slot.drag_strip_rect.intersect(&slot).is_empty());
        assert!(with_slot.caption_buttons_rect.intersect(&slot).is_empty());
    }

    #[test]
    fn fused_title_bar_inline_slot_applies_hysteresis_and_falls_back_when_narrow() {
        let items = vec![WorkspaceTabVisualItem {
            slot_id: 1,
            title: "Settings".to_owned(),
            active: true,
            pinned: false,
            closable: true,
            is_nested: false,
            dirty: false,
            badge: None,
            color_group: None,
            opacity: 1.0,
            icon: WidgetIcon::None,
            icon_badge: None,
            border_highlight: None,
        }];
        let base_layout = compute_fused_title_bar_layout(
            Rect::new(0.0, 0.0, 1280.0, TITLE_BAR_FUSED_HEIGHT),
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
        );
        let occupied = base_layout.tab_strip.occupied_right_x;
        let caption_w = 138.0;
        let gap = 12.0;
        let target_bar_w = occupied + TITLE_BAR_MIN_DRAG_WIDTH + gap * 2.0 + 210.0 + caption_w;
        let bar = Rect::new(0.0, 0.0, target_bar_w, TITLE_BAR_FUSED_HEIGHT);
        let spec_base = TitleBarInlineSlotSpec::new(180.0, 240.0)
            .with_enter_buffer(24.0)
            .with_horizontal_gap(gap);

        let undocked = compute_fused_title_bar_layout_with_inline_slot(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_was_docked(false)),
        );
        assert!(undocked.inline_slot_rect.is_none());

        let stayed_docked = compute_fused_title_bar_layout_with_inline_slot(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_was_docked(true)),
        );
        let slot = stayed_docked
            .inline_slot_rect
            .expect("docked slot stays inside hysteresis band");
        assert!((slot.width() - 210.0).abs() < 0.5);

        let narrow_bar = Rect::new(
            0.0,
            0.0,
            occupied + TITLE_BAR_MIN_DRAG_WIDTH + gap * 2.0 + 120.0 + caption_w,
            TITLE_BAR_FUSED_HEIGHT,
        );
        let dropped = compute_fused_title_bar_layout_with_inline_slot(
            narrow_bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_was_docked(true)),
        );
        assert!(dropped.inline_slot_rect.is_none());
        assert!(
            (dropped.drag_strip_rect.max().x - dropped.caption_buttons_rect.origin.x).abs() < 1e-4
        );
    }

    #[test]
    fn fused_title_bar_inline_slot_center_in_bar_aligns_and_keeps_rects_disjoint() {
        let items = vec![WorkspaceTabVisualItem {
            slot_id: 1,
            title: "Settings".to_owned(),
            active: true,
            pinned: false,
            closable: true,
            is_nested: false,
            dirty: false,
            badge: None,
            color_group: None,
            opacity: 1.0,
            icon: WidgetIcon::None,
            icon_badge: None,
            border_highlight: None,
        }];
        let bar = Rect::new(0.0, 0.0, 1440.0, TITLE_BAR_FUSED_HEIGHT);
        let spec = TitleBarInlineSlotSpec::new(320.0, 480.0)
            .with_height(30.0)
            .with_enter_buffer(24.0)
            .with_horizontal_gap(12.0)
            .with_center_in_bar(true);

        let without = compute_fused_title_bar_layout(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
        );
        let with_slot = compute_fused_title_bar_layout_with_inline_slot(
            bar,
            &items,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
            Some(spec),
        );

        assert_eq!(without.tab_strip, with_slot.tab_strip);
        let slot = with_slot
            .inline_slot_rect
            .expect("centered slot should dock on 1440px bar with 1 tab");
        assert!(
            (slot.center().x - bar.center().x).abs() < 0.5,
            "slot center {} must match bar center {}",
            slot.center().x,
            bar.center().x
        );
        assert!((slot.width() - 480.0).abs() < 1e-4);

        let tab_rect = Rect::new(
            bar.origin.x,
            bar.origin.y,
            (with_slot.tab_strip.occupied_right_x - bar.origin.x).max(0.0),
            bar.size.y,
        );
        let drag = with_slot.drag_strip_rect;
        let caption = with_slot.caption_buttons_rect;
        assert!(drag.width() >= TITLE_BAR_MIN_DRAG_WIDTH - 1e-4);
        assert!(tab_rect.intersect(&drag).is_empty());
        assert!(tab_rect.intersect(&slot).is_empty());
        assert!(tab_rect.intersect(&caption).is_empty());
        assert!(drag.intersect(&slot).is_empty());
        assert!(drag.intersect(&caption).is_empty());
        assert!(slot.intersect(&caption).is_empty());
    }

    #[test]
    fn fused_title_bar_inline_slot_center_in_bar_hysteresis_and_asymmetric_fallback() {
        let single_tab = vec![WorkspaceTabVisualItem {
            slot_id: 1,
            title: "Settings".to_owned(),
            active: true,
            pinned: false,
            closable: true,
            is_nested: false,
            dirty: false,
            badge: None,
            color_group: None,
            opacity: 1.0,
            icon: WidgetIcon::None,
            icon_badge: None,
            border_highlight: None,
        }];
        let base_single = compute_fused_title_bar_layout(
            Rect::new(0.0, 0.0, 1440.0, TITLE_BAR_FUSED_HEIGHT),
            &single_tab,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            138.0,
        );
        let occupied = base_single.tab_strip.occupied_right_x;
        let gap = 12.0;
        let caption_w = 138.0;
        let min_drag = TITLE_BAR_MIN_DRAG_WIDTH;
        let spec_base = TitleBarInlineSlotSpec::new(320.0, 480.0)
            .with_enter_buffer(24.0)
            .with_horizontal_gap(gap)
            .with_center_in_bar(true);

        let left_limit = occupied + min_drag.max(gap);
        let make_bar_for_centered = |centered_w: f32| {
            let total_w = 2.0 * (left_limit + centered_w * 0.5);
            Rect::new(0.0, 0.0, total_w, TITLE_BAR_FUSED_HEIGHT)
        };

        let bar_330 = make_bar_for_centered(330.0);
        let undocked_330 = compute_fused_title_bar_layout_with_inline_slot(
            bar_330,
            &single_tab,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_was_docked(false)),
        );
        assert!(
            undocked_330.inline_slot_rect.is_none(),
            "330px < min_w + enter_buf (344px) must not enter when undocked"
        );
        let docked_330 = compute_fused_title_bar_layout_with_inline_slot(
            bar_330,
            &single_tab,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_was_docked(true)),
        );
        let slot_330 = docked_330
            .inline_slot_rect
            .expect("330px >= min_w (320px) must stay docked");
        assert!((slot_330.width() - 330.0).abs() < 0.5);
        assert!((slot_330.center().x - bar_330.center().x).abs() < 0.5);

        let bar_350 = make_bar_for_centered(350.0);
        let entered_350 = compute_fused_title_bar_layout_with_inline_slot(
            bar_350,
            &single_tab,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_was_docked(false)),
        );
        let slot_350 = entered_350
            .inline_slot_rect
            .expect("350px >= min_w + enter_buf (344px) must enter even when < 504px");
        assert!((slot_350.width() - 350.0).abs() < 0.5);
        assert!((slot_350.center().x - bar_350.center().x).abs() < 0.5);

        let bar_310 = make_bar_for_centered(310.0);
        let dropped_310 = compute_fused_title_bar_layout_with_inline_slot(
            bar_310,
            &single_tab,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_was_docked(true)),
        );
        assert!(dropped_310.inline_slot_rect.is_none());

        let many_tabs: Vec<WorkspaceTabVisualItem> = ["Downloads", "Settings", "Migration"]
            .into_iter()
            .enumerate()
            .map(|(i, title)| WorkspaceTabVisualItem {
                slot_id: (i + 1) as u64,
                title: title.to_owned(),
                active: i == 1,
                pinned: false,
                closable: true,
                is_nested: false,
                dirty: false,
                badge: None,
                color_group: None,
                opacity: 1.0,
                icon: WidgetIcon::None,
                icon_badge: None,
                border_highlight: None,
            })
            .collect();
        let base_many = compute_fused_title_bar_layout(
            Rect::new(0.0, 0.0, 1440.0, TITLE_BAR_FUSED_HEIGHT),
            &many_tabs,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
        );
        let many_left_limit = base_many.tab_strip.occupied_right_x + min_drag.max(gap);
        let bar_asym = Rect::new(
            0.0,
            0.0,
            2.0 * (many_left_limit + 120.0),
            TITLE_BAR_FUSED_HEIGHT,
        );
        let centered_asym = compute_fused_title_bar_layout_with_inline_slot(
            bar_asym,
            &many_tabs,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_was_docked(true)),
        );
        assert!(
            centered_asym.inline_slot_rect.is_none(),
            "asymmetric tabs squeezing center half-width below min_width must return None"
        );
        let right_aligned_asym = compute_fused_title_bar_layout_with_inline_slot(
            bar_asym,
            &many_tabs,
            0.0,
            TabSizingSettings::default(),
            true,
            false,
            true,
            0.0,
            caption_w,
            Some(spec_base.with_center_in_bar(false).with_was_docked(true)),
        );
        assert!(
            right_aligned_asym.inline_slot_rect.is_some(),
            "default right-aligned mode remains backwards compatible on the same bar"
        );
    }

    #[test]
    fn horizontal_tab_list_button_uses_chevron_down_and_releases_space_when_hidden() {
        let items: Vec<WorkspaceTabVisualItem> = (1..=8)
            .map(|i| WorkspaceTabVisualItem::new(i, format!("Tab {i}")))
            .collect();
        let bounds = Rect::new(0.0, 0.0, 320.0, 36.0);
        let sizing = TabSizingSettings::default();

        let shown =
            WorkspaceTabStripLayout::compute(bounds, &items, 0.0, sizing, true, false, false, true);
        let hidden = WorkspaceTabStripLayout::compute(
            bounds, &items, 0.0, sizing, true, false, false, false,
        );

        let tl_rect = shown
            .tab_list_button_rect
            .expect("tab list button must exist when enabled");
        assert_eq!(
            shown.hit_test(&items, tl_rect.center()),
            Some(WorkspaceTabStripHit::TabListButton)
        );
        assert!(hidden.tab_list_button_rect.is_none());

        let expected_reserve = WORKSPACE_TAB_LIST_BUTTON_WIDTH + WORKSPACE_STRIP_BUTTON_GAP;
        assert!(
            (hidden.viewport_rect.size.x - (shown.viewport_rect.size.x + expected_reserve)).abs()
                < 1e-4
        );
        assert!(
            (shown.viewport_rect.origin.x - hidden.viewport_rect.origin.x - expected_reserve).abs()
                < 1e-4
        );

        assert!(hidden.is_overflowing);
        assert!(hidden.scroll_left_button_rect.is_some());
        assert!(hidden.scroll_right_button_rect.is_some());
        assert!(!hidden.can_scroll_left());
        assert!(hidden.can_scroll_right());

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let group_key = 505u64;
        let tl_key = workspace_tab_list_node(group_key);

        let shown_widget = WorkspaceTabStripWidget::embedded(group_key, items.clone());
        assert!(shown_widget.show_tab_list_button);
        let shown_out =
            shown_widget.emit_laid_out(1, bounds, ControlState::default(), &(), &mut text_ctx);
        assert!(shown_out.sub_hits.iter().any(|h| h.node == tl_key));
        assert!(
            shown_out.icons.iter().any(|ic| {
                matches!(
                    ic.source,
                    IconSource::Fluent {
                        icon: FluentIcon::ChevronDown,
                        ..
                    }
                )
            }),
            "horizontal tab list button must render monochrome FluentIcon::ChevronDown"
        );
        assert!(
            !shown_out.icons.iter().any(|ic| {
                matches!(
                    ic.source,
                    IconSource::Fluent {
                        icon: FluentIcon::Search,
                        ..
                    }
                )
            }),
            "horizontal tab list button must not render legacy FluentIcon::Search"
        );

        let hidden_widget =
            WorkspaceTabStripWidget::embedded(group_key, items).with_show_tab_list_button(false);
        let hidden_out =
            hidden_widget.emit_laid_out(1, bounds, ControlState::default(), &(), &mut text_ctx);
        assert!(!hidden_out.sub_hits.iter().any(|h| h.node == tl_key));
    }

    #[test]
    fn resolve_title_bar_inline_slot_respects_left_edge_and_hysteresis() {
        let bar = Rect::new(0.0, 0.0, 1440.0, TITLE_BAR_FUSED_HEIGHT);
        let spec_undocked = TitleBarInlineSlotSpec {
            min_width: 320.0,
            preferred_width: 480.0,
            height: 30.0,
            enter_buffer: 24.0,
            horizontal_gap: 12.0,
            right_reserved_width: 132.0,
            was_docked: false,
            center_in_bar: true,
        };

        let (drag, slot) = resolve_title_bar_inline_slot(bar, 343.0, 138.0, Some(spec_undocked));
        let slot = slot.expect("centered slot must dock when left occupied edge is 343px");
        assert!(((slot.origin.x + slot.size.x * 0.5) - 720.0).abs() < 1e-3);
        assert!(drag.size.x >= TITLE_BAR_MIN_DRAG_WIDTH - 1e-3);
        assert!(slot.origin.x >= 343.0 + TITLE_BAR_MIN_DRAG_WIDTH - 1e-3);

        let (fallback_drag, fallback_slot) =
            resolve_title_bar_inline_slot(bar, 580.0, 138.0, Some(spec_undocked));
        assert!(fallback_slot.is_none());
        assert!((fallback_drag.origin.x - 580.0).abs() < 1e-3);
        assert!((fallback_drag.max().x - (1440.0 - 138.0)).abs() < 1e-3);
    }

    #[test]
    fn tab_visual_offsets_shift_emitted_cards_and_close_buttons() {
        let group_key = 707u64;
        let items = vec![
            WorkspaceTabVisualItem::new(10, "First"),
            WorkspaceTabVisualItem::new(20, "Second"),
        ];
        let bounds = Rect::new(0.0, 0.0, 520.0, 38.0);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let base_widget = WorkspaceTabStripWidget::embedded(group_key, items.clone());
        let base_out =
            base_widget.emit_laid_out(1, bounds, ControlState::default(), &(), &mut text_ctx);

        let shifted_widget = WorkspaceTabStripWidget::embedded(group_key, items)
            .with_tab_visual_offsets(vec![0.0, 48.0]);
        let shifted_out =
            shifted_widget.emit_laid_out(1, bounds, ControlState::default(), &(), &mut text_ctx);

        let card0_key = workspace_tab_card_node(group_key, 10);
        let card1_key = workspace_tab_card_node(group_key, 20);
        let close1_key = workspace_tab_close_node(group_key, 20);

        let base_c0 = base_out
            .sub_hits
            .iter()
            .find(|h| h.node == card0_key)
            .unwrap()
            .bounds
            .origin
            .x;
        let shift_c0 = shifted_out
            .sub_hits
            .iter()
            .find(|h| h.node == card0_key)
            .unwrap()
            .bounds
            .origin
            .x;
        assert!((shift_c0 - base_c0).abs() < 1e-3);

        let base_c1 = base_out
            .sub_hits
            .iter()
            .find(|h| h.node == card1_key)
            .unwrap()
            .bounds
            .origin
            .x;
        let shift_c1 = shifted_out
            .sub_hits
            .iter()
            .find(|h| h.node == card1_key)
            .unwrap()
            .bounds
            .origin
            .x;
        assert!((shift_c1 - base_c1).abs() < 1e-3);

        let base_x1 = base_out
            .sub_hits
            .iter()
            .find(|h| h.node == close1_key)
            .unwrap()
            .bounds
            .origin
            .x;
        let shift_x1 = shifted_out
            .sub_hits
            .iter()
            .find(|h| h.node == close1_key)
            .unwrap()
            .bounds
            .origin
            .x;
        assert!((shift_x1 - base_x1).abs() < 1e-3);

        let base_a11y_c1 = base_out
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == card1_key)
            .unwrap()
            .1
            .bounds
            .origin
            .x;
        let shift_a11y_c1 = shifted_out
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == card1_key)
            .unwrap()
            .1
            .bounds
            .origin
            .x;
        assert!((shift_a11y_c1 - (base_a11y_c1 + 48.0)).abs() < 1e-3);

        let base_a11y_x1 = base_out
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == close1_key)
            .unwrap()
            .1
            .bounds
            .origin
            .x;
        let shift_a11y_x1 = shifted_out
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == close1_key)
            .unwrap()
            .1
            .bounds
            .origin
            .x;
        assert!((shift_a11y_x1 - (base_a11y_x1 + 48.0)).abs() < 1e-3);
    }
}
