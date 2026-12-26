
use accesskit::Role;
use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_anim::{MotionCategory, MotionPolicy, MotionToken, Tween};
use unbound_gpu::GpuPrimitiveInstance;
use unbound_gpu::data::{GpuClipNode, PrimType, SubElement};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CursorKind, HitRegion, KeyDisplayDialect, PointerButton, PointerEvent, Shape,
    ShortcutDisplaySpec,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{LoadingFeedbackPolicy, Token};
use unbound_workspace::{
    DragGuardCancelReason, DragGuardPhase, DragGuardProfile, DragGuardSession,
    DragGuardVisualState, DragPayload, DragSessionArbitrator, DragTypeId, DropCommitVerdict,
    DropContext, DropEffect, DropResponse, DropSafetyClass, DropTarget, DropTargetId,
    resolve_file_drop_effect,
};
pub use unbound_world::virtualize::TreeRow;
use unbound_world::virtualize::{VirtualTree, WindowUpdate};

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::icon_renderer::IconDrawCommand;
use crate::kbd::{KbdSize, KbdVariant};
use crate::menu::MenuItem;
use crate::primitive::{
    curve_stroke, glyphs_with_opacity, instance, outlined, outset_outline, surface,
};
use crate::reorder::{
    DragFinish, DropPlacement, LinearDropPosition, LinearOrderOverlay, LinearReconciledNode,
    PersistedReorderLayout, REORDER_INSERTION_LINE_THICKNESS_DP, ReorderAxis, ReorderDragSession,
    ReorderDropTarget, ReorderMoveDirection, compute_drop_placement_in_rect, reconcile_linear,
    sanitize_linear_overlay,
};
use crate::scroll::{
    ScrollAxis, ScrollBarDesc, ScrollBarOutput, ScrollPointerEvent, ScrollState, ScrollViewDesc,
    emit_scrollbar,
};
use crate::shell::{WidgetIcon, icon_motion_m1_dense, push_icon_badge_command, push_widget_icon_command_with_opacity};
use crate::shortcut_hint::{
    emit_shortcut_hint, emit_shortcut_hint_with_shaper,
};
use crate::skeleton::{
    LoadingGateConfig, LoadingGatePhase, LoadingGateState, LoadingRevealMode, SkeletonDesc,
    SkeletonState,
};
use crate::switch::CONTROL_LAYER;
use crate::text_input::TextEditState;
use crate::tree_search_filter::{
    TreeFilterMode, TreeFilterSnapshot, TreeNodeMatch, TreeSearchFilter,
};
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const TREE_ROW: f32 = 36.0;

pub const TREE_ROW_COMPACT: f32 = 28.0;

pub const TREE_ROW_DENSE: f32 = 24.0;

pub const TREE_INDENT: f32 = 16.0;

pub const TREE_INDENT_COMPRESS_LINEAR_MAX_DEPTH: u16 = 6;

pub const TREE_INDENT_COMPRESS_CAP_DEPTH: u16 = 14;

const TREE_DEPTH_BADGE_GAP: f32 = 4.0;

const TREE_MAX_VISIBLE_INDENT_GUIDES: usize = 128;

pub const TREE_OVERSCAN: f32 = 1.0;

pub const TREE_ICON_SIZE: f32 = 16.0;

pub const TREE_ICON_GAP: f32 = 10.0;

pub const TREE_DIVIDER_HEIGHT: f32 = 14.0;

pub const TREE_FONT_SIZE: f32 = unbound_theme::typography::font_size::BODY;

pub const TREE_FONT_SIZE_DENSE: f32 = unbound_theme::typography::font_size::CAPTION;

pub const TREE_REVEAL_HORIZONTAL_MARGIN: f32 = 16.0;

pub const TREE_CONTEXT_MENU_EXPAND_DEPTH_SUBMENU_ID: &str = "tree.expand_to_depth_submenu";

pub const TREE_CONTEXT_MENU_MAX_INLINE_DEPTH: u16 = 10;

pub type TreeRowIcon = WidgetIcon;

pub const TREE_TRAILING_ICON_SIZE: f32 = 12.0;

const TREE_TRAILING_ICON_INSET: f32 = 10.0;
pub const TREE_MIN_LABEL_WIDTH: f32 = 64.0;
const TREE_SHORTCUT_GAP: f32 = 8.0;
pub const TREE_CHEVRON_COLLAPSED_ANGLE_DEG: f32 = 0.0;
pub const TREE_CHEVRON_EXPANDED_ANGLE_DEG: f32 = 90.0;
pub const TREE_CHEVRON_MOTION: MotionToken = MotionToken::ExpanderExpand;
pub const TREE_SUBTREE_EXPAND_MOTION: MotionToken = MotionToken::ExpanderExpand;
pub const TREE_SUBTREE_COLLAPSE_MOTION: MotionToken = MotionToken::PanelCollapse;
pub const TREE_SUBTREE_FADE_MOTION: MotionToken = MotionToken::OverlayEnter;
pub const TREE_SUBTREE_SLIDE_OFFSET_Y: f32 = -6.0;
const TREE_SUBTREE_MIN_CAP_ROWS: f32 = 6.0;
pub const TREE_LOADING_SKELETON_ROWS: usize = 3;
pub const TREE_LOADING_SKELETON_WIDTH_RATIOS: [f32; TREE_LOADING_SKELETON_ROWS] =
    [0.62, 0.46, 0.54];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRowBadge {
    pub text: String,
    pub text_color: Token,
    pub background: Token,
}

impl TreeRowBadge {
    #[must_use]
    pub fn new(text: impl Into<String>, text_color: Token, background: Token) -> Self {
        Self {
            text: text.into(),
            text_color,
            background,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeRowStatusDot {
    pub color: Token,
}

impl TreeRowStatusDot {
    #[must_use]
    pub const fn new(color: Token) -> Self {
        Self { color }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRowLabelSpan {
    pub text: String,
    pub color: Token,
}

impl TreeRowLabelSpan {
    #[must_use]
    pub fn new(text: impl Into<String>, color: Token) -> Self {
        Self {
            text: text.into(),
            color,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollBehavior {
    #[default]
    Instant,
    Smooth,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RevealAlign {
    #[default]
    Nearest,
    Center,
    Top,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TreeRevealOptions {
    pub behavior: ScrollBehavior,
    pub align: RevealAlign,
}

impl TreeRevealOptions {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            behavior: ScrollBehavior::Instant,
            align: RevealAlign::Nearest,
        }
    }

    #[must_use]
    pub const fn instant(align: RevealAlign) -> Self {
        Self {
            behavior: ScrollBehavior::Instant,
            align,
        }
    }

    #[must_use]
    pub const fn smooth(align: RevealAlign) -> Self {
        Self {
            behavior: ScrollBehavior::Smooth,
            align,
        }
    }

    #[must_use]
    pub const fn with_behavior(mut self, behavior: ScrollBehavior) -> Self {
        self.behavior = behavior;
        self
    }

    #[must_use]
    pub const fn with_align(mut self, align: RevealAlign) -> Self {
        self.align = align;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingReveal {
    occurrence_key: u64,
    options: TreeRevealOptions,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TreeSelectionModifiers {
    pub ctrl: bool,
    pub shift: bool,
}

impl TreeSelectionModifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        shift: false,
    };
    pub const CTRL: Self = Self {
        ctrl: true,
        shift: false,
    };
    pub const SHIFT: Self = Self {
        ctrl: false,
        shift: true,
    };
    pub const CTRL_SHIFT: Self = Self {
        ctrl: true,
        shift: true,
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRowAction {
    pub action_id: u32,
    pub icon: FluentIcon,
    pub color: Option<Token>,
    pub active: bool,
    pub tooltip: String,
}

impl TreeRowAction {
    #[must_use]
    pub fn new(action_id: u32, icon: FluentIcon, tooltip: impl Into<String>) -> Self {
        Self {
            action_id,
            icon,
            color: None,
            active: false,
            tooltip: tooltip.into(),
        }
    }

    #[must_use]
    pub const fn with_color(mut self, color: Token) -> Self {
        self.color = Some(color);
        self
    }

    #[must_use]
    pub const fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeHitClickOutcome {
    TrailingAction {
        occurrence_key: u64,
        action_id: u32,
    },
    ToggledExpand {
        occurrence_key: u64,
    },
    RowSelected {
        occurrence_key: u64,
        activated: bool,
    },
    Ignored,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeRowOptions {
    pub trailing_icon: Option<FluentIcon>,
    pub hide_expand_chevron: bool,
    pub shortcut: Option<ShortcutDisplaySpec>,
    pub shortcut_column_width: Option<f32>,
    pub context_target: bool,
    pub drop_target: bool,
    pub opacity: f32,
    pub icon_badge: Option<(FluentIcon, Option<Token>)>,
    pub trailing_icon_color: Option<Token>,
    pub border_highlight: Option<Token>,
    pub tint_fill: Option<Token>,
    pub label: Option<String>,
    pub chevron_angle_deg: Option<f32>,
    pub clip_rect: Option<Rect>,
    pub scroll_x: f32,
    pub trailing_badge: Option<TreeRowBadge>,
    pub secondary_text: Option<(String, Option<Token>)>,
    pub status_dots: Vec<TreeRowStatusDot>,
    pub label_spans: Vec<TreeRowLabelSpan>,
    pub trailing_actions: Vec<TreeRowAction>,
}

impl Default for TreeRowOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeRowOptions {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            trailing_icon: None,
            hide_expand_chevron: false,
            shortcut: None,
            shortcut_column_width: None,
            context_target: false,
            drop_target: false,
            opacity: 1.0,
            icon_badge: None,
            trailing_icon_color: None,
            border_highlight: None,
            tint_fill: None,
            label: None,
            chevron_angle_deg: None,
            clip_rect: None,
            scroll_x: 0.0,
            trailing_badge: None,
            secondary_text: None,
            status_dots: Vec::new(),
            label_spans: Vec::new(),
            trailing_actions: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_trailing_actions(mut self, actions: Vec<TreeRowAction>) -> Self {
        self.trailing_actions = actions;
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_trailing_icon(mut self, icon: Option<FluentIcon>) -> Self {
        self.trailing_icon = icon;
        self
    }

    #[must_use]
    pub fn with_hide_expand_chevron(mut self, hide: bool) -> Self {
        self.hide_expand_chevron = hide;
        self
    }

    #[must_use]
    pub fn with_shortcut(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.shortcut = shortcut;
        self
    }

    #[must_use]
    pub const fn with_shortcut_column_width(mut self, width: Option<f32>) -> Self {
        self.shortcut_column_width = width;
        self
    }

    #[must_use]
    pub const fn with_context_target(mut self, context_target: bool) -> Self {
        self.context_target = context_target;
        self
    }

    #[must_use]
    pub const fn with_drop_target(mut self, drop_target: bool) -> Self {
        self.drop_target = drop_target;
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
    pub const fn with_trailing_icon_color(mut self, color: Option<Token>) -> Self {
        self.trailing_icon_color = color;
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

    #[must_use]
    pub fn with_chevron_angle_deg(mut self, angle_deg: Option<f32>) -> Self {
        self.chevron_angle_deg = angle_deg.filter(|a| a.is_finite()).map(|a| {
            a.clamp(
                TREE_CHEVRON_COLLAPSED_ANGLE_DEG,
                TREE_CHEVRON_EXPANDED_ANGLE_DEG,
            )
        });
        self
    }

    #[must_use]
    pub const fn with_clip_rect(mut self, clip_rect: Option<Rect>) -> Self {
        self.clip_rect = clip_rect;
        self
    }

    #[must_use]
    pub fn with_scroll_x(mut self, scroll_x: f32) -> Self {
        self.scroll_x = if scroll_x.is_finite() {
            scroll_x.max(0.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub fn with_trailing_badge(mut self, badge: Option<TreeRowBadge>) -> Self {
        self.trailing_badge = badge;
        self
    }

    #[must_use]
    pub fn with_secondary_text(
        mut self,
        text: Option<impl Into<String>>,
        color: Option<Token>,
    ) -> Self {
        self.secondary_text = text.map(|t| (t.into(), color));
        self
    }

    #[must_use]
    pub fn with_status_dots(mut self, dots: Vec<TreeRowStatusDot>) -> Self {
        self.status_dots = dots;
        self
    }

    #[must_use]
    pub fn with_label_spans(mut self, spans: Vec<TreeRowLabelSpan>) -> Self {
        self.label_spans = spans;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TreeViewDensity {
    #[default]
    Standard,
    Compact,
    Dense,
}

impl TreeViewDensity {
    #[must_use]
    pub const fn row_height(self) -> f32 {
        match self {
            Self::Standard => TREE_ROW,
            Self::Compact => TREE_ROW_COMPACT,
            Self::Dense => TREE_ROW_DENSE,
        }
    }

    #[must_use]
    pub const fn font_size(self) -> f32 {
        match self {
            Self::Standard | Self::Compact => TREE_FONT_SIZE,
            Self::Dense => TREE_FONT_SIZE_DENSE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TreeIndentPolicy {
    #[default]
    Linear,
    CappedCompressed,
}

impl TreeIndentPolicy {
    #[must_use]
    pub fn indent_px(self, depth: u16, base_indent: f32) -> f32 {
        let base = if base_indent.is_finite() {
            base_indent.max(0.0)
        } else {
            0.0
        };
        match self {
            Self::Linear => f32::from(depth) * base,
            Self::CappedCompressed => {
                let d = depth.min(TREE_INDENT_COMPRESS_CAP_DEPTH);
                let tier1 = d.min(TREE_INDENT_COMPRESS_LINEAR_MAX_DEPTH);
                let tier2 = d.saturating_sub(TREE_INDENT_COMPRESS_LINEAR_MAX_DEPTH).min(4);
                let tier3 = d.saturating_sub(10);
                (f32::from(tier1) + f32::from(tier2) * 0.5 + f32::from(tier3) * 0.375) * base
            }
        }
    }

    #[must_use]
    pub const fn shows_depth_badge(self, depth: u16) -> bool {
        matches!(self, Self::CappedCompressed) && depth > TREE_INDENT_COMPRESS_CAP_DEPTH
    }

    #[must_use]
    pub fn depth_badge_text(self, depth: u16) -> Option<String> {
        self.shows_depth_badge(depth)
            .then(|| format!("L{depth}"))
    }

    #[must_use]
    pub fn depth_badge_width(self, depth: u16) -> f32 {
        if !self.shows_depth_badge(depth) {
            return 0.0;
        }
        let digits = if depth >= 10_000 {
            5
        } else if depth >= 1_000 {
            4
        } else if depth >= 100 {
            3
        } else {
            2
        };
        let char_count = 1 + digits;
        let badge_font = TREE_FONT_SIZE_DENSE.min(unbound_theme::typography::font_size::MICRO);
        let pad_x = 4.0f32;
        (char_count as f32 * (badge_font * 0.62) + pad_x * 2.0).max(22.0)
    }

    #[must_use]
    fn depth_badge_reserve(self, depth: u16) -> f32 {
        let w = self.depth_badge_width(depth);
        if w > 0.0 {
            w + TREE_DEPTH_BADGE_GAP
        } else {
            0.0
        }
    }
}

#[must_use]
fn is_wide_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3040..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFF
    )
}

#[must_use]
fn estimate_text_width(text: &str, font_size: f32) -> f32 {
    let mut width = 0.0f32;
    for ch in text.chars() {
        width += if is_wide_char(ch) {
            font_size
        } else {
            font_size * 0.58
        };
    }
    width
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeViewEvent {
    Activated {
        occurrence_key: u64,
        logical_id: u64,
    },
    SelectionChanged { selected: Vec<u64> },
    ExpandRequested {
        occurrence_key: u64,
        logical_id: u64,
    },
    Collapsed {
        occurrence_key: u64,
        logical_id: u64,
    },
    ContextMenuRequested {
        occurrence_key: u64,
        logical_id: u64,
        screen_pos: [i32; 2],
    },
    Reordered {
        occurrence_key: u64,
        from_index: usize,
        to_index: usize,
    },
    TrailingActionClicked {
        occurrence_key: u64,
        logical_id: u64,
        action_id: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeViewRow {
    pub row: TreeRow,
    pub item: usize,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeViewDesc {
    pub rect: Rect,
    pub row_height: f32,
    pub density: TreeViewDensity,
    pub indent: f32,
    pub z: u16,
    pub navigation_pane: bool,
    pub indent_guides: bool,
    pub selection_indicator: bool,
    pub shortcut_dialect: KeyDisplayDialect,
    pub drop_target: Option<u64>,
    pub horizontal_scroll: bool,
    pub indent_policy: TreeIndentPolicy,
    pub allow_reorder: bool,
}

impl TreeViewDesc {
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &TreeViewState,
        rows: &[TreeViewRow],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let scroll_y = state.scroll.offset().y;
        let scroll_offset = Vec2::new(0.0, scroll_y);
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let visible = row.rect.max().y > self.rect.origin.y && row.rect.origin.y < self.rect.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                row.rect,
                self.rect.origin,
                scroll_offset,
            );
            let key = crate::layout_transition::stable_layout_item_key_u64(
                "tree_view",
                row.row.id,
            );
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, visible));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::new(
                state.has_active_subtree_transitions(),
                state.subtree_transition_settle_revision(),
            ),
        }
    }

    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            row_height: TREE_ROW,
            density: TreeViewDensity::Standard,
            indent: TREE_INDENT,
            z: 450,
            navigation_pane: false,
            indent_guides: true,
            selection_indicator: true,
            shortcut_dialect: KeyDisplayDialect::host_default(),
            drop_target: None,
            horizontal_scroll: false,
            indent_policy: TreeIndentPolicy::Linear,
            allow_reorder: false,
        }
    }

    #[must_use]
    pub const fn with_allow_reorder(mut self, allow: bool) -> Self {
        self.allow_reorder = allow;
        self
    }

    #[must_use]
    pub const fn with_drop_target(mut self, drop_target: Option<u64>) -> Self {
        self.drop_target = drop_target;
        self
    }

    #[must_use]
    pub const fn with_shortcut_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.shortcut_dialect = dialect;
        self
    }

    #[must_use]
    pub fn with_density(mut self, density: TreeViewDensity) -> Self {
        self.density = density;
        self.row_height = density.row_height();
        self
    }

    #[must_use]
    pub const fn font_size(&self) -> f32 {
        self.density.font_size()
    }

    #[must_use]
    pub const fn with_horizontal_scroll(mut self, enabled: bool) -> Self {
        self.horizontal_scroll = enabled;
        self
    }

    #[must_use]
    pub const fn with_indent_policy(mut self, policy: TreeIndentPolicy) -> Self {
        self.indent_policy = policy;
        self
    }

    #[must_use]
    pub fn indent_for_depth(&self, depth: u16) -> f32 {
        self.indent_policy.indent_px(depth, self.indent)
    }

    #[must_use]
    pub fn with_navigation_pane(mut self, enabled: bool) -> Self {
        self.navigation_pane = enabled;
        if enabled {
            self.indent_guides = false;
            self.selection_indicator = false;
        } else {
            self.indent_guides = true;
            self.selection_indicator = true;
        }
        self
    }

    #[must_use]
    pub fn with_indent_guides(mut self, enabled: bool) -> Self {
        self.indent_guides = enabled;
        self
    }

    #[must_use]
    pub fn with_selection_indicator(mut self, enabled: bool) -> Self {
        self.selection_indicator = enabled;
        self
    }

    #[must_use]
    pub fn scroll_desc(&self, rows: usize) -> ScrollViewDesc {
        ScrollViewDesc::new(
            self.rect,
            unbound_math::Vec2::new(self.rect.size.x, rows as f32 * self.row_height),
        )
    }

    #[must_use]
    pub fn visible_capacity(&self) -> usize {
        (self.rect.size.y / self.row_height).ceil().max(1.0) as usize
    }

    #[must_use]
    pub fn scrollbar_desc(&self, content_height: f32, scroll_offset: f32) -> ScrollBarDesc {
        let mut bar = ScrollBarDesc::vertical(self.rect, content_height, scroll_offset);
        bar.z = self.z.saturating_add(2);
        bar.layer = CONTROL_LAYER;
        bar
    }

    #[must_use]
    pub fn horizontal_scrollbar_desc(&self, content_width: f32, scroll_x: f32) -> ScrollBarDesc {
        let mut bar = ScrollBarDesc::horizontal(self.rect, content_width, scroll_x);
        bar.z = self.z.saturating_add(2);
        bar.layer = CONTROL_LAYER;
        bar
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeCollapsingSnapshotRow {
    pub row: TreeRow,
    pub label: Option<String>,
    pub icon: TreeRowIcon,
    pub options: TreeRowOptions,
}

#[derive(Clone, Debug)]
pub struct SubtreeTransition {
    pub expanding: bool,
    height_tween: Tween,
    fade_tween: Tween,
    pub full_height: f32,
    pub capped_height: f32,
    pub collapsing_snapshot: Vec<TreeCollapsingSnapshotRow>,
}

impl SubtreeTransition {
    #[must_use]
    pub fn height_progress(&self) -> f32 {
        self.height_tween.value().clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn fade_progress(&self) -> f32 {
        self.fade_tween.value().clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn is_height_settled(&self) -> bool {
        self.height_tween.is_settled()
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.height_tween.is_settled() && self.fade_tween.is_settled()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeRowRenderEffect {
    pub y_offset: f32,
    pub opacity: f32,
    pub clip_rect: Option<Rect>,
    pub clip_content_y_range: Option<(f32, f32)>,
}

impl Default for TreeRowRenderEffect {
    fn default() -> Self {
        Self {
            y_offset: 0.0,
            opacity: 1.0,
            clip_rect: None,
            clip_content_y_range: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeCollapsingRowLayout {
    pub parent_id: u64,
    pub row: TreeRow,
    pub label: Option<String>,
    pub icon: TreeRowIcon,
    pub options: TreeRowOptions,
    pub content_y: f32,
    pub rect: Rect,
    pub opacity: f32,
    pub clip_content_y_range: (f32, f32),
    pub clip_rect: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeSkeletonRowLayout {
    pub parent_id: u64,
    pub index: usize,
    pub depth: u16,
    pub content_y: f32,
    pub rect: Rect,
    pub width_ratio: f32,
    pub opacity: f32,
    pub skeleton_state: SkeletonState,
}

#[derive(Debug)]
pub struct TreeViewState {
    pub tree: VirtualTree,
    pub scroll: ScrollState,
    pub selected: FxHashSet<u64>,
    selection_anchor: Option<u64>,
    pub focused: Option<u64>,
    pub hovered: Option<u64>,
    pub context_target: Option<u64>,
    pub drop_target: Option<u64>,
    drag_guard: DragGuardSession,
    pub renaming: Option<(u64, TextEditState)>,
    pub pending_events: Vec<TreeViewEvent>,
    pub row_icons: FxHashMap<u64, TreeRowIcon>,
    pub row_trailing_icons: FxHashMap<u64, FluentIcon>,
    pub row_trailing_actions: FxHashMap<u64, Vec<TreeRowAction>>,
    pub row_opacities: FxHashMap<u64, f32>,
    pub row_icon_badges: FxHashMap<u64, (FluentIcon, Option<Token>)>,
    pub row_trailing_icon_colors: FxHashMap<u64, Token>,
    pub row_border_highlights: FxHashMap<u64, Token>,
    pub row_tint_fills: FxHashMap<u64, Token>,
    pub row_shortcuts: FxHashMap<u64, ShortcutDisplaySpec>,
    row_hidden_chevrons: FxHashSet<u64>,
    row_labels: FxHashMap<u64, String>,
    row_dividers_before: FxHashSet<u64>,
    divider_prefix_sums: Vec<u32>,
    requested_loads: FxHashSet<u64>,
    order: Vec<TreeRow>,
    parent: FxHashMap<u64, u64>,
    pub last_window: WindowUpdate,
    viewport_height: f32,
    scrollbar_hovered: bool,
    scrollbar_drag: Option<(f32, f32)>,
    search_filter: TreeSearchFilter,
    chevron_animations: FxHashMap<u64, Tween>,
    subtree_transitions: FxHashMap<u64, SubtreeTransition>,
    subtree_transition_settle_revision: u64,
    pending_expand_transitions: FxHashSet<u64>,
    loading_gates: FxHashMap<u64, LoadingGateState>,
    motion_policy: MotionPolicy,
    loading_feedback_policy: LoadingFeedbackPolicy,
    loading_feedback_policy_override: Option<LoadingFeedbackPolicy>,
    viewport_width: f32,
    horizontal_scroll_enabled: bool,
    cached_indent: f32,
    cached_indent_policy: TreeIndentPolicy,
    row_widths: FxHashMap<u64, f32>,
    cached_max_row_width: f32,
    row_width_dirty: bool,
    explicit_content_width: f32,
    h_scrollbar_hovered: bool,
    h_scrollbar_drag: Option<(f32, f32)>,
    pending_reveal: Option<PendingReveal>,
    row_trailing_badges: FxHashMap<u64, TreeRowBadge>,
    row_secondary_texts: FxHashMap<u64, (String, Option<Token>)>,
    row_status_dots: FxHashMap<u64, Vec<TreeRowStatusDot>>,
    row_label_spans: FxHashMap<u64, Vec<TreeRowLabelSpan>>,
    truncated_row_labels: FxHashSet<u64>,
    reorder_overlay: Option<LinearOrderOverlay>,
    reorder_drag: ReorderDragSession,
    persisted_reorder_dirty: bool,
    persisted_reorder_revision: u64,
    reorder_commit_revision: u64,
    declared_root_ids: Vec<u64>,
}

impl TreeViewState {
    #[must_use]
    pub fn new(row_height: f32) -> Self {
        Self {
            tree: VirtualTree::new(row_height, TREE_OVERSCAN),
            scroll: ScrollState::new(),
            selected: FxHashSet::default(),
            selection_anchor: None,
            focused: None,
            hovered: None,
            context_target: None,
            drop_target: None,
            drag_guard: DragGuardSession::new(),
            renaming: None,
            pending_events: Vec::new(),
            row_icons: FxHashMap::default(),
            row_trailing_icons: FxHashMap::default(),
            row_trailing_actions: FxHashMap::default(),
            row_opacities: FxHashMap::default(),
            row_icon_badges: FxHashMap::default(),
            row_trailing_icon_colors: FxHashMap::default(),
            row_border_highlights: FxHashMap::default(),
            row_tint_fills: FxHashMap::default(),
            row_shortcuts: FxHashMap::default(),
            row_hidden_chevrons: FxHashSet::default(),
            row_labels: FxHashMap::default(),
            row_dividers_before: FxHashSet::default(),
            divider_prefix_sums: Vec::new(),
            requested_loads: FxHashSet::default(),
            order: Vec::new(),
            parent: FxHashMap::default(),
            last_window: WindowUpdate::default(),
            viewport_height: 0.0,
            scrollbar_hovered: false,
            scrollbar_drag: None,
            search_filter: TreeSearchFilter::new(),
            chevron_animations: FxHashMap::default(),
            subtree_transitions: FxHashMap::default(),
            subtree_transition_settle_revision: 0,
            pending_expand_transitions: FxHashSet::default(),
            loading_gates: FxHashMap::default(),
            motion_policy: MotionPolicy::normal(),
            loading_feedback_policy: LoadingFeedbackPolicy::default(),
            loading_feedback_policy_override: None,
            viewport_width: 0.0,
            horizontal_scroll_enabled: false,
            cached_indent: TREE_INDENT,
            cached_indent_policy: TreeIndentPolicy::Linear,
            row_widths: FxHashMap::default(),
            cached_max_row_width: 0.0,
            row_width_dirty: false,
            explicit_content_width: 0.0,
            h_scrollbar_hovered: false,
            h_scrollbar_drag: None,
            pending_reveal: None,
            row_trailing_badges: FxHashMap::default(),
            row_secondary_texts: FxHashMap::default(),
            row_status_dots: FxHashMap::default(),
            row_label_spans: FxHashMap::default(),
            truncated_row_labels: FxHashSet::default(),
            reorder_overlay: None,
            reorder_drag: ReorderDragSession::new(ReorderAxis::Vertical),
            persisted_reorder_dirty: false,
            persisted_reorder_revision: 0,
            reorder_commit_revision: 0,
            declared_root_ids: Vec::new(),
        }
    }

    #[must_use]
    pub fn new_with_density(density: TreeViewDensity) -> Self {
        Self::new(density.row_height())
    }

    pub fn drain_events(&mut self) -> Vec<TreeViewEvent> {
        std::mem::take(&mut self.pending_events)
    }

    pub fn set_row_icon(&mut self, occurrence_key: u64, icon: TreeRowIcon) {
        if icon == TreeRowIcon::None {
            self.row_icons.remove(&occurrence_key);
        } else {
            self.row_icons.insert(occurrence_key, icon);
        }
        self.row_width_dirty = true;
    }

    #[must_use]
    pub fn row_icon(&self, occurrence_key: u64) -> TreeRowIcon {
        self.row_icons
            .get(&occurrence_key)
            .cloned()
            .unwrap_or(TreeRowIcon::None)
    }

    pub fn set_row_trailing_icon(&mut self, occurrence_key: u64, icon: Option<FluentIcon>) {
        if let Some(icon) = icon {
            self.row_trailing_icons.insert(occurrence_key, icon);
        } else {
            self.row_trailing_icons.remove(&occurrence_key);
        }
        self.row_width_dirty = true;
    }

    #[must_use]
    pub fn row_trailing_icon(&self, occurrence_key: u64) -> Option<FluentIcon> {
        self.row_trailing_icons.get(&occurrence_key).copied()
    }

    pub fn set_row_hide_expand_chevron(&mut self, occurrence_key: u64, hide: bool) {
        if hide {
            self.row_hidden_chevrons.insert(occurrence_key);
        } else {
            self.row_hidden_chevrons.remove(&occurrence_key);
        }
    }

    #[must_use]
    pub fn is_row_expand_chevron_hidden(&self, occurrence_key: u64) -> bool {
        self.row_hidden_chevrons.contains(&occurrence_key)
    }

    pub fn set_row_shortcut(&mut self, occurrence_key: u64, shortcut: Option<ShortcutDisplaySpec>) {
        if let Some(spec) = shortcut {
            self.row_shortcuts.insert(occurrence_key, spec);
        } else {
            self.row_shortcuts.remove(&occurrence_key);
        }
    }

    #[must_use]
    pub fn row_shortcut(&self, occurrence_key: u64) -> Option<&ShortcutDisplaySpec> {
        self.row_shortcuts.get(&occurrence_key)
    }

    pub fn set_context_target(&mut self, id: Option<u64>) {
        self.context_target = id;
    }

    #[must_use]
    pub const fn context_target(&self) -> Option<u64> {
        self.context_target
    }

    pub fn set_drop_target(&mut self, id: Option<u64>) {
        self.drop_target = id;
    }

    pub fn clear_drop_target(&mut self) {
        self.drop_target = None;
    }

    #[must_use]
    pub const fn drop_target(&self) -> Option<u64> {
        self.drop_target
    }

    #[must_use]
    pub fn is_drop_target(&self, occurrence_key: u64) -> bool {
        self.drop_target == Some(occurrence_key)
    }

    pub fn drop_target_at(&mut self, desc: &TreeViewDesc, point: Vec2) -> Option<u64> {
        if !desc.rect.contains_point(point) {
            self.drop_target = None;
            return None;
        }
        let hit = self
            .rows(desc)
            .into_iter()
            .find(|row| row.rect.contains_point(point))
            .map(|row| row.row.id);
        self.drop_target = hit;
        hit
    }

    #[must_use]
    pub const fn drag_guard(&self) -> &DragGuardSession {
        &self.drag_guard
    }

    pub fn drag_guard_mut(&mut self) -> &mut DragGuardSession {
        &mut self.drag_guard
    }

    pub fn begin_node_drag_press(
        &mut self,
        occurrence_key: u64,
        source_container_id: Option<DropTargetId>,
        pointer: Vec2,
        now_ms: u64,
        click_count: u8,
    ) -> DragGuardPhase {
        self.drag_guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [f64::from(pointer.x), f64::from(pointer.y)],
            now_ms,
            click_count,
            Some(DropTargetId::new(occurrence_key)),
            source_container_id,
        )
    }

    pub fn update_node_drag_pointer(
        &mut self,
        desc: &TreeViewDesc,
        pointer: Vec2,
        safety: DropSafetyClass,
        effect: DropEffect,
        now_ms: u64,
    ) -> (DragGuardPhase, Option<u64>, DropResponse) {
        let phase = self
            .drag_guard
            .on_pointer_move([f64::from(pointer.x), f64::from(pointer.y)], now_ms);
        if !self.drag_guard.is_dragging() {
            self.drop_target = None;
            return (phase, None, DropResponse::Ignore);
        }
        let hit = self.drop_target_at(desc, pointer);
        let response = match hit {
            Some(row_id) => {
                let label = self
                    .row_labels
                    .get(&row_id)
                    .cloned()
                    .unwrap_or_else(|| format!("Node {row_id}"));
                let highlight_rect = self
                    .rows(desc)
                    .into_iter()
                    .find(|row| row.row.id == row_id)
                    .map(|row| [row.rect.origin.x, row.rect.origin.y, row.rect.size.x, row.rect.size.y]);
                DropResponse::Accept {
                    effect,
                    target_label: label,
                    highlight_rect,
                    safety,
                }
            }
            None => DropResponse::Ignore,
        };
        self.drag_guard
            .update_hover(hit.map(DropTargetId::new), &response, now_ms);
        (phase, hit, response)
    }

    pub fn evaluate_node_drop_release(
        &mut self,
        desc: &TreeViewDesc,
        release_pos: Vec2,
        safety: DropSafetyClass,
        effect: DropEffect,
        now_ms: u64,
    ) -> DropCommitVerdict {
        let hit = self.drop_target_at(desc, release_pos);
        let response = match hit {
            Some(row_id) => DropResponse::Accept {
                effect,
                target_label: self
                    .row_labels
                    .get(&row_id)
                    .cloned()
                    .unwrap_or_else(|| format!("Node {row_id}")),
                highlight_rect: None,
                safety,
            },
            None => DropResponse::Ignore,
        };
        let verdict = self.drag_guard.evaluate_release(
            [f64::from(release_pos.x), f64::from(release_pos.y)],
            hit.map(DropTargetId::new),
            &response,
            now_ms,
        );
        self.drop_target = None;
        verdict
    }

    pub fn cancel_node_drag(
        &mut self,
        arbitrator: Option<&mut DragSessionArbitrator>,
    ) -> DragGuardCancelReason {
        self.drop_target = None;
        if let Some(arb) = arbitrator {
            let _ = self.drag_guard.cancel_with_arbitrator(arb);
            DragGuardCancelReason::ExplicitCancel
        } else {
            self.drag_guard.cancel()
        }
    }

    #[must_use]
    pub fn drag_guard_visual_state(&self, now_ms: u64) -> Option<DragGuardVisualState> {
        self.drag_guard.visual_state(now_ms)
    }

    #[must_use]
    pub const fn is_reordering(&self) -> bool {
        self.reorder_drag.is_dragging()
    }

    #[must_use]
    pub const fn reorder_drop_target(&self) -> Option<&ReorderDropTarget> {
        self.reorder_drag.drop_target()
    }

    #[must_use]
    pub const fn is_persisted_reorder_dirty(&self) -> bool {
        self.persisted_reorder_dirty
    }

    pub fn take_persisted_reorder_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.persisted_reorder_dirty, false)
    }

    #[must_use]
    pub const fn persisted_reorder_revision(&self) -> u64 {
        self.persisted_reorder_revision
    }

    #[must_use]
    pub const fn reorder_commit_revision(&self) -> u64 {
        self.reorder_commit_revision
    }

    pub fn cancel_reorder_drag(&mut self) -> bool {
        self.reorder_drag.cancel()
    }

    #[must_use]
    fn is_top_level_root(&self, occurrence_key: u64) -> bool {
        !self.parent.contains_key(&occurrence_key)
            && self
                .order
                .iter()
                .any(|row| row.id == occurrence_key && row.depth == 0)
    }

    #[must_use]
    pub fn projected_root_ids(&self, roots: &[TreeRow]) -> Vec<u64> {
        let Some(overlay) = &self.reorder_overlay else {
            return roots.iter().map(|r| r.id).collect();
        };
        let keys: Vec<String> = roots.iter().map(|r| r.id.to_string()).collect();
        let reconciled = reconcile_linear(&keys, overlay, 0);
        let mut out = Vec::with_capacity(roots.len());
        for node in reconciled.projected {
            if let LinearReconciledNode::Item(key) = node
                && let Ok(id) = key.parse::<u64>()
                && roots.iter().any(|r| r.id == id)
            {
                out.push(id);
            }
        }
        out
    }

    fn project_roots(&self, roots: &[TreeRow]) -> Vec<TreeRow> {
        let Some(overlay) = &self.reorder_overlay else {
            return roots.to_vec();
        };
        let keys: Vec<String> = roots.iter().map(|r| r.id.to_string()).collect();
        let reconciled = reconcile_linear(&keys, overlay, 0);
        let mut out = Vec::with_capacity(roots.len());
        for node in reconciled.projected {
            if let LinearReconciledNode::Item(key) = node
                && let Ok(id) = key.parse::<u64>()
                && let Some(row) = roots.iter().copied().find(|r| r.id == id)
            {
                out.push(row);
            }
        }
        out
    }

    pub fn hydrate_reorder_layout(&mut self, layout: &PersistedReorderLayout) -> bool {
        let PersistedReorderLayout::Linear(overlay) = layout else {
            return false;
        };
        self.reorder_overlay = Some(sanitize_linear_overlay(overlay, 0));
        self.reorder_drag.cancel();
        true
    }

    #[must_use]
    pub fn export_reorder_layout(&self, roots: &[TreeRow]) -> Option<PersistedReorderLayout> {
        let overlay = self.reorder_overlay.as_ref()?;
        let keys: Vec<String> = roots.iter().map(|r| r.id.to_string()).collect();
        let reconciled = reconcile_linear(&keys, overlay, 0);
        Some(PersistedReorderLayout::Linear(reconciled.export_overlay))
    }

    pub fn reset_reorder_layout(&mut self) -> bool {
        self.reorder_drag.cancel();
        let changed = self.reorder_overlay.take().is_some();
        if changed {
            self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
            self.mark_persisted_reorder_dirty();
        }
        changed
    }

    #[must_use]
    pub fn reorder_insertion_line_rect(&self, desc: &TreeViewDesc) -> Option<Rect> {
        if !desc.allow_reorder || !self.is_reordering() {
            return None;
        }
        let drop_target = self.reorder_drop_target()?;
        let target_id = drop_target.target_id.parse::<u64>().ok()?;
        let item_idx = self
            .order
            .iter()
            .position(|row| row.id == target_id && row.depth == 0)?;
        let row_y = desc.rect.origin.y
            + self.item_y_with_row_height(item_idx, desc.row_height)
            - self.scroll.offset().y;
        let thickness = REORDER_INSERTION_LINE_THICKNESS_DP;
        let raw_y = match drop_target.placement {
            DropPlacement::Before => row_y,
            DropPlacement::After | DropPlacement::IntoGroup => row_y + desc.row_height - thickness,
        };
        let max_y = (desc.rect.max().y - thickness).max(desc.rect.origin.y);
        let line_y = raw_y.clamp(desc.rect.origin.y, max_y);
        Some(Rect::new(
            desc.rect.origin.x,
            line_y,
            desc.rect.width(),
            thickness,
        ))
    }

    pub fn handle_reorder_pointer_event(
        &mut self,
        desc: &TreeViewDesc,
        event: PointerEvent,
        now_ms: u64,
    ) -> bool {
        if !desc.allow_reorder {
            return false;
        }
        match event {
            PointerEvent::Down {
                position,
                button: PointerButton::Left,
                ..
            } => {
                if !desc.rect.contains_point(position) {
                    self.reorder_drag.cancel();
                    return false;
                }
                let hit = self
                    .rows(desc)
                    .into_iter()
                    .find(|row| row.rect.contains_point(position));
                let Some(row) = hit else {
                    self.reorder_drag.cancel();
                    return false;
                };
                if !self.is_top_level_root(row.row.id) {
                    self.reorder_drag.cancel();
                    return false;
                }
                self.reorder_drag
                    .begin_press_at(row.row.id.to_string(), position, now_ms);
                true
            }
            PointerEvent::Move { position, .. }
            | PointerEvent::DragStart { position, .. }
            | PointerEvent::Drag { position, .. } => {
                if self.reorder_drag.is_pending() || self.reorder_drag.is_dragging() {
                    let _ = self.reorder_drag.update_pointer_at(position, now_ms);
                    if self.reorder_drag.is_dragging() {
                        let target = self.compute_root_drop_target(desc, position);
                        self.reorder_drag.set_drop_target(target);
                    }
                    return true;
                }
                false
            }
            PointerEvent::Up {
                button: PointerButton::Left,
                ..
            } => match self.reorder_drag.finish_pointer_up_at(now_ms) {
                DragFinish::Click { .. } | DragFinish::None => false,
                DragFinish::Drop { source_id, target } => {
                    if let Some(drop_target) = target {
                        let linear_pos = match drop_target.placement {
                            DropPlacement::Before => LinearDropPosition::Before,
                            DropPlacement::After | DropPlacement::IntoGroup => {
                                LinearDropPosition::After
                            }
                        };
                        let _ = self.commit_root_reorder_move(
                            &source_id,
                            &drop_target.target_id,
                            linear_pos,
                        );
                    }
                    true
                }
            },
            PointerEvent::CaptureLost { .. } => self.reorder_drag.cancel(),
            _ => false,
        }
    }

    pub fn handle_reorder_command<F>(
        &mut self,
        desc: &TreeViewDesc,
        command_id: &str,
        roots: &[TreeRow],
        children_of: F,
    ) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        if !desc.allow_reorder || roots.len() < 2 || self.renaming.is_some() {
            return false;
        }
        let direction = match command_id {
            unbound_input::commands::builtin_commands::REORDER_MOVE_UP => ReorderMoveDirection::Up,
            unbound_input::commands::builtin_commands::REORDER_MOVE_DOWN => {
                ReorderMoveDirection::Down
            }
            unbound_input::commands::builtin_commands::REORDER_MOVE_TOP => {
                ReorderMoveDirection::Top
            }
            unbound_input::commands::builtin_commands::REORDER_MOVE_BOTTOM => {
                ReorderMoveDirection::Bottom
            }
            _ => return false,
        };
        let Some(focused_id) = self.focused else {
            return false;
        };
        if !roots.iter().any(|r| r.id == focused_id) {
            return false;
        }
        let keys: Vec<String> = roots.iter().map(|r| r.id.to_string()).collect();
        let before_order = self.projected_root_ids(roots);
        let Some(from_index) = before_order.iter().position(|&id| id == focused_id) else {
            return false;
        };
        let mut overlay = self
            .reorder_overlay
            .as_ref()
            .map(|ov| reconcile_linear(&keys, ov, 0).export_overlay)
            .unwrap_or_else(|| LinearOrderOverlay::from_item_ids(keys.iter().cloned()));
        let source_key = focused_id.to_string();
        if !overlay.reorder_step(&source_key, direction) {
            return false;
        }
        let after_reconciled = reconcile_linear(&keys, &overlay, 0);
        let after_order: Vec<u64> = after_reconciled
            .projected
            .iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(key) => key.parse::<u64>().ok(),
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect();
        if after_order == before_order {
            return false;
        }
        let Some(to_index) = after_order.iter().position(|&id| id == focused_id) else {
            return false;
        };
        self.reorder_overlay = Some(after_reconciled.export_overlay);
        self.rebuild(roots, children_of);
        self.focused = Some(focused_id);
        self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
        self.mark_persisted_reorder_dirty();
        self.pending_events.push(TreeViewEvent::Reordered {
            occurrence_key: focused_id,
            from_index,
            to_index,
        });
        true
    }

    fn mark_persisted_reorder_dirty(&mut self) {
        self.persisted_reorder_dirty = true;
        self.persisted_reorder_revision = self.persisted_reorder_revision.saturating_add(1);
    }

    fn compute_root_drop_target(
        &mut self,
        desc: &TreeViewDesc,
        position: Vec2,
    ) -> Option<ReorderDropTarget> {
        let visible_rows = self.rows(desc);
        let root_rows: Vec<TreeViewRow> = visible_rows
            .iter()
            .copied()
            .filter(|r| r.row.depth == 0 && self.is_top_level_root(r.row.id))
            .collect();
        let first_root = *root_rows.first()?;
        let last_root = *root_rows.last()?;

        if position.y < first_root.rect.origin.y {
            return Some(ReorderDropTarget::new(
                first_root.row.id.to_string(),
                DropPlacement::Before,
            ));
        }
        if position.y >= last_root.rect.max().y {
            return Some(ReorderDropTarget::new(
                last_root.row.id.to_string(),
                DropPlacement::After,
            ));
        }
        for row in visible_rows {
            if position.y >= row.rect.origin.y && position.y < row.rect.max().y {
                if row.row.depth != 0 || !self.is_top_level_root(row.row.id) {
                    return None;
                }
                let placement = compute_drop_placement_in_rect(
                    position,
                    row.rect,
                    ReorderAxis::Vertical,
                    false,
                );
                return Some(ReorderDropTarget::new(row.row.id.to_string(), placement));
            }
        }
        None
    }

    fn commit_root_reorder_move(
        &mut self,
        source_key: &str,
        target_key: &str,
        position: LinearDropPosition,
    ) -> bool {
        let Ok(source_id) = source_key.parse::<u64>() else {
            return false;
        };
        let Ok(target_id) = target_key.parse::<u64>() else {
            return false;
        };
        if !self.declared_root_ids.contains(&source_id)
            || !self.declared_root_ids.contains(&target_id)
        {
            return false;
        }
        let keys: Vec<String> = self
            .declared_root_ids
            .iter()
            .map(ToString::to_string)
            .collect();
        let before_order: Vec<u64> = match &self.reorder_overlay {
            Some(ov) => reconcile_linear(&keys, ov, 0)
                .projected
                .into_iter()
                .filter_map(|node| match node {
                    LinearReconciledNode::Item(key) => key.parse::<u64>().ok(),
                    LinearReconciledNode::UserSeparator { .. } => None,
                })
                .collect(),
            None => self.declared_root_ids.clone(),
        };
        let Some(from_index) = before_order.iter().position(|&id| id == source_id) else {
            return false;
        };
        let mut overlay = self
            .reorder_overlay
            .as_ref()
            .map(|ov| reconcile_linear(&keys, ov, 0).export_overlay)
            .unwrap_or_else(|| LinearOrderOverlay::from_item_ids(keys.iter().cloned()));
        if !overlay.move_node(source_key, target_key, position) {
            return false;
        }
        let after_reconciled = reconcile_linear(&keys, &overlay, 0);
        let after_order: Vec<u64> = after_reconciled
            .projected
            .iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(key) => key.parse::<u64>().ok(),
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect();
        if after_order == before_order {
            return false;
        }
        let Some(to_index) = after_order.iter().position(|&id| id == source_id) else {
            return false;
        };
        self.reorder_overlay = Some(after_reconciled.export_overlay);
        self.focused = Some(source_id);
        self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
        self.mark_persisted_reorder_dirty();
        self.pending_events.push(TreeViewEvent::Reordered {
            occurrence_key: source_id,
            from_index,
            to_index,
        });
        true
    }

    pub fn set_row_opacity(&mut self, occurrence_key: u64, opacity: f32) {
        let clamped = opacity.clamp(0.0, 1.0);
        if (clamped - 1.0).abs() <= f32::EPSILON {
            self.row_opacities.remove(&occurrence_key);
        } else {
            self.row_opacities.insert(occurrence_key, clamped);
        }
    }

    #[must_use]
    pub fn row_opacity(&self, occurrence_key: u64) -> f32 {
        self.row_opacities
            .get(&occurrence_key)
            .copied()
            .unwrap_or(1.0)
    }

    pub fn set_row_icon_badge(
        &mut self,
        occurrence_key: u64,
        badge: Option<(FluentIcon, Option<Token>)>,
    ) {
        if let Some(badge) = badge {
            self.row_icon_badges.insert(occurrence_key, badge);
        } else {
            self.row_icon_badges.remove(&occurrence_key);
        }
    }

    #[must_use]
    pub fn row_icon_badge(&self, occurrence_key: u64) -> Option<(FluentIcon, Option<Token>)> {
        self.row_icon_badges.get(&occurrence_key).copied()
    }

    pub fn set_row_trailing_icon_color(&mut self, occurrence_key: u64, color: Option<Token>) {
        if let Some(color) = color {
            self.row_trailing_icon_colors.insert(occurrence_key, color);
        } else {
            self.row_trailing_icon_colors.remove(&occurrence_key);
        }
    }

    #[must_use]
    pub fn row_trailing_icon_color(&self, occurrence_key: u64) -> Option<Token> {
        self.row_trailing_icon_colors.get(&occurrence_key).copied()
    }

    pub fn set_row_border_highlight(&mut self, occurrence_key: u64, border: Option<Token>) {
        if let Some(border) = border {
            self.row_border_highlights.insert(occurrence_key, border);
        } else {
            self.row_border_highlights.remove(&occurrence_key);
        }
    }

    #[must_use]
    pub fn row_border_highlight(&self, occurrence_key: u64) -> Option<Token> {
        self.row_border_highlights.get(&occurrence_key).copied()
    }

    pub fn set_row_tint_fill(&mut self, occurrence_key: u64, tint: Option<Token>) {
        if let Some(tint) = tint {
            self.row_tint_fills.insert(occurrence_key, tint);
        } else {
            self.row_tint_fills.remove(&occurrence_key);
        }
    }

    #[must_use]
    pub fn row_tint_fill(&self, occurrence_key: u64) -> Option<Token> {
        self.row_tint_fills.get(&occurrence_key).copied()
    }

    pub fn set_row_trailing_badge(
        &mut self,
        occurrence_key: u64,
        badge: Option<TreeRowBadge>,
    ) {
        if let Some(badge) = badge {
            self.row_trailing_badges.insert(occurrence_key, badge);
        } else {
            self.row_trailing_badges.remove(&occurrence_key);
        }
        self.row_width_dirty = true;
    }

    #[must_use]
    pub fn row_trailing_badge(&self, occurrence_key: u64) -> Option<&TreeRowBadge> {
        self.row_trailing_badges.get(&occurrence_key)
    }

    pub fn set_row_secondary_text(
        &mut self,
        occurrence_key: u64,
        text: Option<impl Into<String>>,
        color: Option<Token>,
    ) {
        if let Some(text) = text {
            self.row_secondary_texts
                .insert(occurrence_key, (text.into(), color));
        } else {
            self.row_secondary_texts.remove(&occurrence_key);
        }
        self.row_width_dirty = true;
    }

    #[must_use]
    pub fn row_secondary_text(&self, occurrence_key: u64) -> Option<(&str, Option<Token>)> {
        self.row_secondary_texts
            .get(&occurrence_key)
            .map(|(text, color)| (text.as_str(), *color))
    }

    pub fn set_row_status_dots(&mut self, occurrence_key: u64, dots: Vec<TreeRowStatusDot>) {
        if dots.is_empty() {
            self.row_status_dots.remove(&occurrence_key);
        } else {
            self.row_status_dots.insert(occurrence_key, dots);
        }
        self.row_width_dirty = true;
    }

    #[must_use]
    pub fn row_status_dots(&self, occurrence_key: u64) -> &[TreeRowStatusDot] {
        self.row_status_dots
            .get(&occurrence_key)
            .map_or(&[], Vec::as_slice)
    }

    pub fn set_row_label_spans(&mut self, occurrence_key: u64, spans: Vec<TreeRowLabelSpan>) {
        if spans.is_empty() {
            self.row_label_spans.remove(&occurrence_key);
        } else {
            self.row_label_spans.insert(occurrence_key, spans);
        }
        self.row_width_dirty = true;
    }

    #[must_use]
    pub fn row_label_spans(&self, occurrence_key: u64) -> &[TreeRowLabelSpan] {
        self.row_label_spans
            .get(&occurrence_key)
            .map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn shortcut_column_width(
        &self,
        dialect: KeyDisplayDialect,
        text_ctx: Option<&mut TextCtx<'_>>,
    ) -> f32 {
        crate::menu::measure_shortcut_column_width(
            self.row_shortcuts.values().filter(|s| !s.is_empty()),
            dialect,
            KbdSize::Xs,
            KbdVariant::Plain,
            text_ctx,
        )
    }

    #[must_use]
    pub fn row_options(&self, occurrence_key: u64) -> TreeRowOptions {
        TreeRowOptions {
            trailing_icon: self.row_trailing_icon(occurrence_key),
            hide_expand_chevron: self.is_row_expand_chevron_hidden(occurrence_key),
            shortcut: self.row_shortcut(occurrence_key).cloned(),
            shortcut_column_width: None,
            context_target: self.context_target == Some(occurrence_key),
            drop_target: self.drop_target == Some(occurrence_key),
            opacity: self.row_opacity(occurrence_key),
            icon_badge: self.row_icon_badge(occurrence_key),
            trailing_icon_color: self.row_trailing_icon_color(occurrence_key),
            border_highlight: self.row_border_highlight(occurrence_key),
            tint_fill: self.row_tint_fill(occurrence_key),
            label: None,
            chevron_angle_deg: self.chevron_animations.get(&occurrence_key).map(Tween::value),
            clip_rect: None,
            scroll_x: if self.horizontal_scroll_enabled {
                self.scroll.offset().x.max(0.0)
            } else {
                0.0
            },
            trailing_badge: self.row_trailing_badge(occurrence_key).cloned(),
            secondary_text: self.row_secondary_texts.get(&occurrence_key).cloned(),
            status_dots: self.row_status_dots(occurrence_key).to_vec(),
            label_spans: self.row_label_spans(occurrence_key).to_vec(),
            trailing_actions: self.row_trailing_actions(occurrence_key).to_vec(),
        }
    }

    pub fn set_row_label(&mut self, id: u64, label: impl Into<String>) {
        self.row_labels.insert(id, label.into());
        self.row_width_dirty = true;
    }

    #[must_use]
    pub fn row_label(&self, id: u64) -> Option<&str> {
        self.row_labels.get(&id).map(String::as_str)
    }

    pub fn clear_row_labels(&mut self) {
        self.row_labels.clear();
        self.row_width_dirty = true;
    }

    fn rebuild_divider_prefix_sums(&mut self) {
        self.divider_prefix_sums.clear();
        if self.row_dividers_before.is_empty() || self.order.is_empty() {
            return;
        }
        self.divider_prefix_sums.reserve(self.order.len());
        let mut acc = 0u32;
        for row in &self.order {
            if self.row_dividers_before.contains(&row.id) {
                acc = acc.saturating_add(1);
            }
            self.divider_prefix_sums.push(acc);
        }
    }

    pub fn set_row_divider_before(&mut self, id: u64, enabled: bool) {
        let changed = if enabled {
            self.row_dividers_before.insert(id)
        } else {
            self.row_dividers_before.remove(&id)
        };
        if changed {
            self.rebuild_divider_prefix_sums();
        }
    }

    #[must_use]
    pub fn has_row_divider_before(&self, id: u64) -> bool {
        self.row_dividers_before.contains(&id)
    }

    pub fn clear_row_dividers(&mut self) {
        self.row_dividers_before.clear();
        self.divider_prefix_sums.clear();
    }

    #[must_use]
    pub fn hovered_row(&self) -> Option<u64> {
        self.hovered
    }

    pub fn hover_at(&mut self, desc: &TreeViewDesc, point: Vec2) -> Option<u64> {
        if !desc.rect.contains_point(point) {
            self.hovered = None;
            return None;
        }
        let hit = self
            .rows(desc)
            .into_iter()
            .find(|row| row.rect.contains_point(point))
            .map(|row| row.row.id);
        self.hovered = hit;
        hit
    }

    pub fn clear_hover(&mut self) {
        self.hovered = None;
    }

    #[must_use]
    pub const fn search_filter(&self) -> &TreeSearchFilter {
        &self.search_filter
    }

    #[must_use]
    pub fn search_filter_mut(&mut self) -> &mut TreeSearchFilter {
        &mut self.search_filter
    }

    pub fn apply_search_filter<F>(
        &mut self,
        query: &str,
        roots: &[TreeRow],
        children_of: F,
    ) -> TreeFilterSnapshot
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let mut all_ids = Vec::new();
        let mut current_expanded = FxHashSet::default();
        let mut visited = FxHashSet::default();
        let mut stack: Vec<u64> = roots.iter().rev().map(|r| r.id).collect();
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            all_ids.push(id);
            if self.tree.is_expanded(id) {
                current_expanded.insert(id);
            }
            for child in children_of(id).into_iter().rev() {
                stack.push(child.id);
            }
        }

        let root_ids: Vec<u64> = roots.iter().map(|r| r.id).collect();
        let row_labels = &self.row_labels;
        let snapshot = self.search_filter.apply(
            query,
            &root_ids,
            &current_expanded,
            |id| row_labels.get(&id).map(String::as_str),
            |id| children_of(id).into_iter().map(|r| r.id).collect(),
        );

        if let Some(ref restored) = snapshot.restored_expanded {
            for id in all_ids {
                self.tree.set_expanded(id, restored.contains(&id));
                self.chevron_animations.remove(&id);
                self.subtree_transitions.remove(&id);
                self.pending_expand_transitions.remove(&id);
            }
            self.rebuild(roots, children_of);
        } else if snapshot.active {
            for &id in &snapshot.auto_expanded {
                self.tree.set_expanded(id, true);
                self.chevron_animations.remove(&id);
                self.subtree_transitions.remove(&id);
                self.pending_expand_transitions.remove(&id);
            }
            match snapshot.mode {
                TreeFilterMode::PruneWithAncestors => {
                    let filtered_roots: Vec<TreeRow> = roots
                        .iter()
                        .copied()
                        .filter(|r| self.search_filter.is_visible(r.id))
                        .collect();
                    let visible_ids: FxHashSet<u64> = self
                        .search_filter
                        .matched_order()
                        .iter()
                        .copied()
                        .chain(
                            all_ids
                                .into_iter()
                                .filter(|id| self.search_filter.is_visible(*id)),
                        )
                        .collect();
                    self.rebuild(&filtered_roots, |id| {
                        children_of(id)
                            .into_iter()
                            .filter(|r| visible_ids.contains(&r.id))
                            .collect()
                    });
                }
                TreeFilterMode::HighlightJump => {
                    self.rebuild(roots, children_of);
                    if let Some(active) = self.search_filter.active_match() {
                        self.focused = Some(active);
                        if let Some(pos) = self.order.iter().position(|r| r.id == active) {
                            self.reveal(pos);
                        }
                    }
                }
            }
        }

        snapshot
    }

    pub fn clear_search_filter<F>(&mut self, roots: &[TreeRow], children_of: F)
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let _ = self.apply_search_filter("", roots, children_of);
    }

    pub fn next_search_match(&mut self) -> Option<u64> {
        let hit = self.search_filter.next_match();
        if let Some(id) = hit {
            self.focused = Some(id);
            if let Some(pos) = self.order.iter().position(|r| r.id == id) {
                self.reveal(pos);
            }
        }
        hit
    }

    pub fn prev_search_match(&mut self) -> Option<u64> {
        let hit = self.search_filter.prev_match();
        if let Some(id) = hit {
            self.focused = Some(id);
            if let Some(pos) = self.order.iter().position(|r| r.id == id) {
                self.reveal(pos);
            }
        }
        hit
    }

    #[must_use]
    pub fn search_match_info(&self, id: u64) -> Option<&TreeNodeMatch> {
        self.search_filter.match_info(id)
    }

    pub fn rebuild<F>(&mut self, roots: &[TreeRow], children_of: F)
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        self.declared_root_ids = roots.iter().map(|r| r.id).collect();
        let projected_roots = self.project_roots(roots);
        self.order.clear();
        self.parent.clear();
        self.divider_prefix_sums.clear();
        let track_dividers = !self.row_dividers_before.is_empty();
        let mut divider_acc = 0u32;
        let mut stack: Vec<(TreeRow, Option<u64>)> =
            projected_roots.iter().rev().map(|row| (*row, None)).collect();
        while let Some((mut row, parent)) = stack.pop() {
            row.expanded = self.tree.is_expanded(row.id);
            if row.is_loaded {
                self.requested_loads.remove(&row.id);
            }
            if track_dividers {
                if self.row_dividers_before.contains(&row.id) {
                    divider_acc = divider_acc.saturating_add(1);
                }
                self.divider_prefix_sums.push(divider_acc);
            }
            self.order.push(row);
            if let Some(parent) = parent {
                self.parent.insert(row.id, parent);
            }
            if row.expanded && row.is_loaded {
                for child in children_of(row.id).into_iter().rev() {
                    stack.push((child, Some(row.id)));
                }
            }
        }
        self.recompute_max_row_width();
        self.tree.rebuild(&projected_roots, children_of);
        self.reconcile_transitions_and_loading_gates_after_rebuild();
    }

    #[must_use]
    pub fn row_count(&self) -> usize {
        self.order.len()
    }

    #[must_use]
    pub fn visible_order(&self) -> &[TreeRow] {
        &self.order
    }

    #[must_use]
    pub fn row(&self, id: u64) -> Option<TreeRow> {
        self.order.iter().copied().find(|row| row.id == id)
    }

    #[must_use]
    pub fn parent_of(&self, id: u64) -> Option<u64> {
        self.parent.get(&id).copied()
    }

    #[must_use]
    pub fn scroll_offset(&self) -> f32 {
        self.scroll.offset().y
    }

    #[must_use]
    pub fn scroll_offset_x(&self) -> f32 {
        self.scroll.offset().x
    }

    #[must_use]
    pub fn scroll_offset_xy(&self) -> Vec2 {
        self.scroll.offset()
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.scroll.is_animating() || self.has_active_animations(self.motion_policy)
    }

    pub fn request_expand(&mut self, occurrence_key: u64) -> bool {
        let Some(row) = self.row(occurrence_key) else {
            return false;
        };
        if !row.has_children {
            return false;
        }
        if !row.is_loaded {
            let was_expanded = self.tree.is_expanded(occurrence_key);
            self.tree.set_expanded(occurrence_key, true);
            if !was_expanded {
                self.start_chevron_animation(occurrence_key, true);
            }
            if !row.is_loading && self.requested_loads.insert(occurrence_key) {
                self.pending_events.push(TreeViewEvent::ExpandRequested {
                    occurrence_key,
                    logical_id: row.logical_id,
                });
                return true;
            }
            return false;
        }
        if !self.tree.is_expanded(occurrence_key) {
            self.tree.set_expanded(occurrence_key, true);
            self.start_chevron_animation(occurrence_key, true);
            return true;
        }
        false
    }

    pub fn set_expanded<F>(
        &mut self,
        id: u64,
        expanded: bool,
        roots: &[TreeRow],
        children_of: F,
    ) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        if self.tree.is_expanded(id) == expanded {
            return false;
        }
        let target_row = self.row(id);
        if expanded {
            if let Some(row) = target_row {
                if row.has_children && !row.is_loaded {
                    self.tree.set_expanded(id, true);
                    self.start_chevron_animation(id, true);
                    if !row.is_loading && self.requested_loads.insert(id) {
                        self.pending_events.push(TreeViewEvent::ExpandRequested {
                            occurrence_key: id,
                            logical_id: row.logical_id,
                        });
                    }
                    self.rebuild(roots, children_of);
                    return true;
                }
            }
            if target_row.is_some() {
                self.pending_expand_transitions.insert(id);
            }
        } else {
            self.requested_loads.remove(&id);
            self.pending_expand_transitions.remove(&id);
            self.loading_gates.remove(&id);
            if let Some(row) = target_row {
                self.pending_events.push(TreeViewEvent::Collapsed {
                    occurrence_key: id,
                    logical_id: row.logical_id,
                });
                self.prepare_subtree_collapse_transition(id);
            }
        }
        self.tree.set_expanded(id, expanded);
        self.start_chevron_animation(id, expanded);
        self.rebuild(roots, children_of);
        true
    }

    pub fn sync_expanded_animated(&mut self, occurrence_key: u64, expanded: bool) -> bool {
        if self.tree.is_expanded(occurrence_key) == expanded {
            return false;
        }
        let existed = self.row(occurrence_key).is_some();
        if !expanded {
            self.pending_expand_transitions.remove(&occurrence_key);
            self.loading_gates.remove(&occurrence_key);
            if existed {
                self.prepare_subtree_collapse_transition(occurrence_key);
            }
        } else if existed {
            self.pending_expand_transitions.insert(occurrence_key);
        }
        self.tree.set_expanded(occurrence_key, expanded);
        if existed {
            self.start_chevron_animation(occurrence_key, expanded);
        }
        true
    }

    fn start_chevron_animation(&mut self, occurrence_key: u64, expanded: bool) {
        let target = if expanded {
            TREE_CHEVRON_EXPANDED_ANGLE_DEG
        } else {
            TREE_CHEVRON_COLLAPSED_ANGLE_DEG
        };
        let current = self.chevron_animations.get(&occurrence_key).map_or(
            if expanded {
                TREE_CHEVRON_COLLAPSED_ANGLE_DEG
            } else {
                TREE_CHEVRON_EXPANDED_ANGLE_DEG
            },
            Tween::value,
        );
        let travel = (target - current).abs();
        if travel <= f32::EPSILON {
            self.chevron_animations.remove(&occurrence_key);
            return;
        }
        let mut tween = Tween::new(current, target, TREE_CHEVRON_MOTION);
        let full_span = TREE_CHEVRON_EXPANDED_ANGLE_DEG - TREE_CHEVRON_COLLAPSED_ANGLE_DEG;
        if full_span > 0.0 && travel < full_span {
            tween.duration = TREE_CHEVRON_MOTION.duration().secs() * (travel / full_span);
        }
        self.chevron_animations.insert(occurrence_key, tween);
    }

    #[must_use]
    pub fn active_chevron_animation_count(&self) -> usize {
        self.chevron_animations.len()
    }

    #[must_use]
    pub fn has_active_chevron_animations(&self) -> bool {
        !self.chevron_animations.is_empty()
    }

    pub fn snap_chevron_animations(&mut self) {
        self.chevron_animations.clear();
    }

    #[must_use]
    pub fn chevron_angle_deg(&self, occurrence_key: u64) -> f32 {
        if let Some(tween) = self.chevron_animations.get(&occurrence_key) {
            return tween.value();
        }
        if self.tree.is_expanded(occurrence_key) {
            TREE_CHEVRON_EXPANDED_ANGLE_DEG
        } else {
            TREE_CHEVRON_COLLAPSED_ANGLE_DEG
        }
    }

    pub fn step_chevron_animations(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        if self.chevron_animations.is_empty() {
            return false;
        }
        let mut settled_keys = Vec::new();
        for (&key, tween) in &mut self.chevron_animations {
            if !tween.step(dt, policy) {
                settled_keys.push(key);
            }
        }
        for key in settled_keys {
            self.chevron_animations.remove(&key);
        }
        true
    }
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
        if policy.should_snap_for(MotionCategory::Movement, false) {
            let before = self.subtree_transitions.len();
            for transition in self.subtree_transitions.values_mut() {
                transition.height_tween.snap_to(if transition.expanding { 1.0 } else { 0.0 });
                transition.collapsing_snapshot.clear();
                transition.collapsing_snapshot.shrink_to_fit();
            }
            self.subtree_transitions.retain(|_, t| !t.is_settled());
            if self.subtree_transitions.len() < before {
                self.subtree_transition_settle_revision =
                    self.subtree_transition_settle_revision.wrapping_add(1);
            }
        }
    }

    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    pub fn set_loading_feedback_policy_override(
        &mut self,
        policy: Option<LoadingFeedbackPolicy>,
    ) {
        self.loading_feedback_policy_override = policy.map(LoadingFeedbackPolicy::normalized);
        if let Some(p) = self.loading_feedback_policy_override {
            self.apply_loading_feedback_policy_inner(p);
        }
    }

    pub fn set_loading_feedback_policy(&mut self, policy: LoadingFeedbackPolicy) {
        let normalized = policy.normalized();
        self.loading_feedback_policy_override = Some(normalized);
        self.apply_loading_feedback_policy_inner(normalized);
    }

    pub fn sync_inherited_policies(
        &mut self,
        motion_policy: MotionPolicy,
        loading_feedback_policy: LoadingFeedbackPolicy,
    ) {
        self.set_motion_policy(motion_policy);
        let effective = self
            .loading_feedback_policy_override
            .unwrap_or_else(|| loading_feedback_policy.normalized());
        self.apply_loading_feedback_policy_inner(effective);
    }

    #[must_use]
    pub const fn loading_feedback_policy(&self) -> LoadingFeedbackPolicy {
        self.loading_feedback_policy
    }

    fn apply_loading_feedback_policy_inner(&mut self, policy: LoadingFeedbackPolicy) {
        let normalized = policy.normalized();
        if self.loading_feedback_policy == normalized {
            return;
        }
        self.loading_feedback_policy = normalized;
        let cfg = Self::tree_loading_gate_config(normalized);
        for gate in self.loading_gates.values_mut() {
            gate.set_config(cfg);
        }
    }

    const fn tree_loading_gate_config(policy: LoadingFeedbackPolicy) -> LoadingGateConfig {
        LoadingGateConfig::from_policy(policy).with_reveal_mode(LoadingRevealMode::CrossFade)
    }

    fn effective_visible_capacity(&self, row_height: f32) -> usize {
        let rh = if row_height.is_finite() && row_height > 0.0 {
            row_height
        } else {
            TREE_ROW
        };
        if self.viewport_height > 0.0 {
            (self.viewport_height / rh).ceil().max(1.0) as usize
        } else {
            TREE_SUBTREE_MIN_CAP_ROWS as usize
        }
    }

    fn subtree_range_in_order(&self, parent_idx: usize) -> std::ops::Range<usize> {
        let parent_depth = self.order[parent_idx].depth;
        let mut end = parent_idx + 1;
        while end < self.order.len() && self.order[end].depth > parent_depth {
            end += 1;
        }
        (parent_idx + 1)..end
    }

    fn subtree_height_for_range(&self, range: &std::ops::Range<usize>, row_height: f32) -> f32 {
        if range.is_empty() {
            return 0.0;
        }
        let count = range.len() as f32;
        let dividers = if self.divider_prefix_sums.is_empty() {
            0
        } else {
            let end_div = self.divider_count_up_to(range.end - 1);
            let before_div = if range.start > 0 {
                self.divider_count_up_to(range.start - 1)
            } else {
                0
            };
            end_div.saturating_sub(before_div)
        };
        count * row_height + dividers as f32 * TREE_DIVIDER_HEIGHT
    }

    fn capped_transition_height(&self, full_height: f32, row_height: f32) -> f32 {
        let cap = self
            .viewport_height
            .max(row_height * TREE_SUBTREE_MIN_CAP_ROWS);
        full_height.max(0.0).min(cap)
    }

    fn prepare_subtree_collapse_transition(&mut self, parent_id: u64) {
        if self
            .motion_policy
            .should_snap_for(MotionCategory::Movement, false)
        {
            self.subtree_transitions.remove(&parent_id);
            return;
        }
        let Some(parent_idx) = self.order.iter().position(|r| r.id == parent_id) else {
            self.subtree_transitions.remove(&parent_id);
            return;
        };
        let range = self.subtree_range_in_order(parent_idx);
        if range.is_empty() {
            self.subtree_transitions.remove(&parent_id);
            return;
        }
        let rh = self.row_height();
        let full_height = self.subtree_height_for_range(&range, rh);
        let capped_height = self.capped_transition_height(full_height, rh);
        if capped_height <= f32::EPSILON {
            self.subtree_transitions.remove(&parent_id);
            return;
        }

        let prev = self.subtree_transitions.remove(&parent_id);
        let start_progress = prev.as_ref().map_or(1.0, SubtreeTransition::height_progress);
        let start_fade = prev.as_ref().map_or(1.0, SubtreeTransition::fade_progress);
        if start_progress <= f32::EPSILON {
            return;
        }

        let max_snapshot = self.effective_visible_capacity(rh) + 2;
        let snapshot_len = range.len().min(max_snapshot);
        let collapsing_snapshot: Vec<TreeCollapsingSnapshotRow> = self.order
            [range.start..range.start + snapshot_len]
            .iter()
            .copied()
            .map(|row| {
                let id = row.id;
                TreeCollapsingSnapshotRow {
                    row,
                    label: self.row_label(id).map(str::to_owned),
                    icon: self.row_icon(id),
                    options: self.row_options(id),
                }
            })
            .collect();

        let mut height_tween = Tween::new(start_progress, 0.0, TREE_SUBTREE_COLLAPSE_MOTION);
        if start_progress < 1.0 {
            height_tween.duration =
                TREE_SUBTREE_COLLAPSE_MOTION.duration().secs() * start_progress;
        }
        let mut fade_tween = if self
            .motion_policy
            .should_snap_for(MotionCategory::SurfaceFade, false)
        {
            Tween::settled(1.0, TREE_SUBTREE_FADE_MOTION)
        } else {
            let mut t = Tween::new(start_fade, 0.0, TREE_SUBTREE_COLLAPSE_MOTION);
            if start_fade < 1.0 {
                t.duration = TREE_SUBTREE_COLLAPSE_MOTION.duration().secs() * start_fade;
            }
            t
        };
        if self
            .motion_policy
            .should_snap_for(MotionCategory::SurfaceFade, false)
        {
            fade_tween.snap_to(1.0);
        }

        self.subtree_transitions.insert(
            parent_id,
            SubtreeTransition {
                expanding: false,
                height_tween,
                fade_tween,
                full_height,
                capped_height,
                collapsing_snapshot,
            },
        );
    }

    fn start_subtree_expand_transition(&mut self, parent_id: u64) {
        let Some(parent_idx) = self.order.iter().position(|r| r.id == parent_id) else {
            return;
        };
        let range = self.subtree_range_in_order(parent_idx);
        if range.is_empty() {
            self.subtree_transitions.remove(&parent_id);
            return;
        }
        let rh = self.row_height();
        let full_height = self.subtree_height_for_range(&range, rh);
        let capped_height = self.capped_transition_height(full_height, rh);
        if capped_height <= f32::EPSILON {
            self.subtree_transitions.remove(&parent_id);
            return;
        }

        let prev = self.subtree_transitions.remove(&parent_id);
        let start_progress = prev.as_ref().map_or(0.0, SubtreeTransition::height_progress);
        let start_fade = prev.as_ref().map_or(0.0, SubtreeTransition::fade_progress);

        let movement_snap = self
            .motion_policy
            .should_snap_for(MotionCategory::Movement, false);
        let fade_snap = self
            .motion_policy
            .should_snap_for(MotionCategory::SurfaceFade, false);
        if movement_snap && fade_snap {
            return;
        }

        let height_tween = if movement_snap || (1.0 - start_progress) <= f32::EPSILON {
            Tween::settled(1.0, TREE_SUBTREE_EXPAND_MOTION)
        } else {
            let mut t = Tween::new(start_progress, 1.0, TREE_SUBTREE_EXPAND_MOTION);
            let remaining = (1.0 - start_progress).clamp(0.0, 1.0);
            if remaining < 1.0 {
                t.duration = TREE_SUBTREE_EXPAND_MOTION.duration().secs() * remaining;
            }
            t
        };

        let fade_tween = if fade_snap || (1.0 - start_fade) <= f32::EPSILON {
            Tween::settled(1.0, TREE_SUBTREE_FADE_MOTION)
        } else {
            let mut t = Tween::new(start_fade, 1.0, TREE_SUBTREE_FADE_MOTION);
            let remaining = (1.0 - start_fade).clamp(0.0, 1.0);
            if remaining < 1.0 {
                t.duration = TREE_SUBTREE_FADE_MOTION.duration().secs() * remaining;
            }
            t
        };

        let transition = SubtreeTransition {
            expanding: true,
            height_tween,
            fade_tween,
            full_height,
            capped_height,
            collapsing_snapshot: Vec::new(),
        };
        if !transition.is_settled() {
            self.subtree_transitions.insert(parent_id, transition);
        }
    }

    fn reconcile_transitions_and_loading_gates_after_rebuild(&mut self) {
        let mut present_ids: FxHashSet<u64> = FxHashSet::default();
        let mut fast_loaded_nodes: Vec<u64> = Vec::new();
        let gate_cfg = Self::tree_loading_gate_config(self.loading_feedback_policy);

        for &row in &self.order {
            present_ids.insert(row.id);
            if row.expanded && !row.is_loaded && row.is_loading {
                if let Some(gate) = self.loading_gates.get_mut(&row.id) {
                    gate.set_config(gate_cfg);
                    gate.set_loading_with_policy(true, self.motion_policy);
                } else {
                    self.loading_gates
                        .insert(row.id, LoadingGateState::loading(gate_cfg));
                }
            } else if let Some(gate) = self.loading_gates.get_mut(&row.id) {
                if !row.expanded {
                    self.loading_gates.remove(&row.id);
                } else {
                    let was_pending = gate.phase() == LoadingGatePhase::PendingDelay;
                    gate.set_loading_with_policy(false, self.motion_policy);
                    if gate.phase() == LoadingGatePhase::Ready {
                        self.loading_gates.remove(&row.id);
                        if was_pending && row.is_loaded {
                            fast_loaded_nodes.push(row.id);
                        }
                    }
                }
            }
        }

        self.loading_gates.retain(|id, _| present_ids.contains(id));
        self.subtree_transitions
            .retain(|id, _| present_ids.contains(id));

        let pending: Vec<u64> = self.pending_expand_transitions.drain().collect();
        for id in pending {
            if present_ids.contains(&id)
                && self.tree.is_expanded(id)
                && !self.loading_gates.contains_key(&id)
            {
                self.start_subtree_expand_transition(id);
            }
        }
        for id in fast_loaded_nodes {
            if present_ids.contains(&id) && self.tree.is_expanded(id) {
                self.start_subtree_expand_transition(id);
            }
        }
    }

    #[must_use]
    pub fn has_active_subtree_transitions(&self) -> bool {
        !self.subtree_transitions.is_empty()
    }

    #[must_use]
    pub const fn subtree_transition_settle_revision(&self) -> u64 {
        self.subtree_transition_settle_revision
    }

    #[must_use]
    pub fn active_subtree_transition_count(&self) -> usize {
        self.subtree_transitions.len()
    }

    #[must_use]
    pub fn subtree_transition(&self, occurrence_key: u64) -> Option<&SubtreeTransition> {
        self.subtree_transitions.get(&occurrence_key)
    }

    #[must_use]
    pub fn active_loading_gate_count(&self) -> usize {
        self.loading_gates.len()
    }

    #[must_use]
    pub fn loading_gate(&self, occurrence_key: u64) -> Option<&LoadingGateState> {
        self.loading_gates.get(&occurrence_key)
    }

    pub fn snap_all_animations(&mut self) {
        self.chevron_animations.clear();
        if !self.subtree_transitions.is_empty() {
            self.subtree_transitions.clear();
            self.subtree_transition_settle_revision =
                self.subtree_transition_settle_revision.wrapping_add(1);
        }
        self.pending_expand_transitions.clear();
    }

    #[must_use]
    pub fn next_discrete_wake_ms(&self) -> Option<u32> {
        self.loading_gates
            .values()
            .filter_map(LoadingGateState::next_discrete_wake_ms)
            .min()
    }

    #[must_use]
    pub fn has_active_animations(&self, policy: MotionPolicy) -> bool {
        !self.chevron_animations.is_empty()
            || !self.subtree_transitions.is_empty()
            || self
                .loading_gates
                .values()
                .any(|g| g.needs_continuous_animation(policy))
    }

    pub fn step_animations(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        self.motion_policy = policy;
        let chevron_dirty = self.step_chevron_animations(dt, policy);

        let mut subtree_dirty = false;
        if !self.subtree_transitions.is_empty() {
            subtree_dirty = true;
            let snap_movement = policy.should_snap_for(MotionCategory::Movement, false);
            let snap_fade = policy.should_snap_for(MotionCategory::SurfaceFade, false);
            let mut settled = Vec::new();
            for (&key, transition) in &mut self.subtree_transitions {
                if snap_movement {
                    transition
                        .height_tween
                        .snap_to(if transition.expanding { 1.0 } else { 0.0 });
                    if !transition.collapsing_snapshot.is_empty() {
                        transition.collapsing_snapshot.clear();
                        transition.collapsing_snapshot.shrink_to_fit();
                    }
                } else {
                    let _ = transition.height_tween.step(dt, policy);
                }

                if snap_fade {
                    transition.fade_tween.snap_to(1.0);
                } else if transition.expanding {
                    let _ = transition.fade_tween.step(dt, policy);
                } else {
                    transition
                        .fade_tween
                        .snap_to(transition.height_tween.value().clamp(0.0, 1.0));
                }

                if transition.is_settled() {
                    settled.push(key);
                }
            }
            if !settled.is_empty() {
                for key in settled {
                    self.subtree_transitions.remove(&key);
                }
                self.subtree_transition_settle_revision =
                    self.subtree_transition_settle_revision.wrapping_add(1);
            }
        }

        let mut loading_dirty = false;
        if !self.loading_gates.is_empty() {
            let mut ready_keys = Vec::new();
            let decorative_enabled = !policy.should_snap_for(MotionCategory::Decorative, false);
            for (&key, gate) in &mut self.loading_gates {
                let prev_phase = gate.phase();
                let prev_opacity = gate.placeholder_opacity();
                let _ = gate.tick(dt, policy);
                let next_phase = gate.phase();
                let phase_changed = next_phase != prev_phase;
                let shimmer_running =
                    next_phase == LoadingGatePhase::Visible && decorative_enabled;
                let crossfade_active = prev_phase == LoadingGatePhase::Revealing
                    || next_phase == LoadingGatePhase::Revealing
                    || (gate.placeholder_opacity() - prev_opacity).abs() > 1e-5;
                if phase_changed || shimmer_running || crossfade_active {
                    loading_dirty = true;
                }
                if next_phase == LoadingGatePhase::Ready {
                    ready_keys.push(key);
                }
            }
            for key in ready_keys {
                self.loading_gates.remove(&key);
            }
        }

        chevron_dirty || subtree_dirty || loading_dirty
    }

    #[must_use]
    pub fn row_render_effect(&self, desc: &TreeViewDesc, item: usize) -> TreeRowRenderEffect {
        if (self.subtree_transitions.is_empty() && self.loading_gates.is_empty())
            || item >= self.order.len()
        {
            return TreeRowRenderEffect::default();
        }
        let rh = desc.row_height;
        let scroll_desc = self.effective_scroll_desc(desc);
        let clamped_scroll_y = scroll_desc.clamp_offset(self.scroll.offset()).y;
        self.row_render_effect_internal(desc, item, rh, clamped_scroll_y)
    }

    fn active_effect_parent_indices(&self) -> Vec<usize> {
        let mut active_parents: Vec<usize> = self
            .subtree_transitions
            .keys()
            .chain(self.loading_gates.keys())
            .filter_map(|&pid| self.order.iter().position(|r| r.id == pid))
            .collect();
        active_parents.sort_unstable();
        active_parents.dedup();
        active_parents
    }

    fn max_upward_effect_shift(&self, active_parents: &[usize]) -> f32 {
        let mut max_shift = 0.0f32;
        for &parent_idx in active_parents {
            let parent_id = self.order[parent_idx].id;
            if let Some(transition) = self.subtree_transitions.get(&parent_id)
                && transition.expanding
            {
                let hp = transition.height_progress();
                let h = transition.capped_height * hp;
                max_shift += (transition.capped_height - h).max(0.0)
                    + ((1.0 - hp) * TREE_SUBTREE_SLIDE_OFFSET_Y.abs()).max(0.0);
            }
        }
        max_shift
    }

    fn row_render_effect_internal(
        &self,
        desc: &TreeViewDesc,
        item: usize,
        row_height: f32,
        clamped_scroll_y: f32,
    ) -> TreeRowRenderEffect {
        if self.subtree_transitions.is_empty() && self.loading_gates.is_empty() {
            return TreeRowRenderEffect::default();
        }
        let active_parents = self.active_effect_parent_indices();
        self.row_render_effect_with_parents(desc, item, row_height, clamped_scroll_y, &active_parents)
    }

    fn row_render_effect_with_parents(
        &self,
        desc: &TreeViewDesc,
        item: usize,
        row_height: f32,
        clamped_scroll_y: f32,
        active_parents: &[usize],
    ) -> TreeRowRenderEffect {
        if active_parents.is_empty() {
            return TreeRowRenderEffect::default();
        }
        let mut disp_y = 0.0f32;
        let mut slide_dy = 0.0f32;
        let mut opacity = 1.0f32;
        let mut clip_range: Option<(f32, f32)> = None;

        let mut cumulative_disp_before_parent = 0.0f32;
        let movement_enabled = !self
            .motion_policy
            .should_snap_for(MotionCategory::Movement, false);

        for &parent_idx in active_parents {
            let parent_id = self.order[parent_idx].id;
            let range = self.subtree_range_in_order(parent_idx);
            let parent_bottom_content = self.item_y_with_row_height(parent_idx, row_height)
                + row_height
                + cumulative_disp_before_parent;

            if let Some(transition) = self.subtree_transitions.get(&parent_id) {
                let hp = transition.height_progress();
                let h = transition.capped_height * hp;
                if transition.expanding {
                    if item >= range.start && item < range.end {
                        if !transition.is_height_settled() {
                            slide_dy += (1.0 - hp) * TREE_SUBTREE_SLIDE_OFFSET_Y;
                            let band = (parent_bottom_content, parent_bottom_content + h);
                            clip_range = Some(match clip_range {
                                Some((a, b)) => (a.max(band.0), b.min(band.1)),
                                None => band,
                            });
                        }
                        opacity *= transition.fade_progress();
                    } else if item >= range.end {
                        let shift = -(transition.capped_height - h);
                        disp_y += shift;
                    }
                    if item > parent_idx && range.end <= item {
                        cumulative_disp_before_parent += -(transition.capped_height - h);
                    }
                } else {
                    if item > parent_idx {
                        disp_y += h;
                        cumulative_disp_before_parent += h;
                    }
                }
            }

            if let Some(gate) = self.loading_gates.get(&parent_id)
                && gate.show_placeholder()
            {
                let skeleton_h = TREE_LOADING_SKELETON_ROWS as f32 * row_height;
                let subtree_h = self.subtree_height_for_range(&range, row_height);
                match gate.phase() {
                    LoadingGatePhase::Visible => {
                        if item >= range.start && item < range.end {
                            opacity = 0.0;
                        } else if item >= range.end {
                            let shift = skeleton_h - subtree_h;
                            disp_y += shift;
                            cumulative_disp_before_parent += shift;
                        }
                    }
                    LoadingGatePhase::Revealing => {
                        let t = gate.content_opacity();
                        if item >= range.start && item < range.end {
                            opacity *= t;
                        } else if item >= range.end {
                            let shift = if movement_enabled {
                                let current_h = skeleton_h + (subtree_h - skeleton_h) * t;
                                current_h - subtree_h
                            } else {
                                0.0
                            };
                            disp_y += shift;
                            cumulative_disp_before_parent += shift;
                        }
                    }
                    LoadingGatePhase::PendingDelay | LoadingGatePhase::Ready => {}
                }
            }
        }

        let clip_rect = clip_range.map(|(min_y, max_y)| {
            let screen_y = desc.rect.origin.y + min_y - clamped_scroll_y;
            let height = (max_y - min_y).max(0.0);
            Rect::new(desc.rect.origin.x, screen_y, desc.rect.size.x, height)
        });

        TreeRowRenderEffect {
            y_offset: disp_y + slide_dy,
            opacity: opacity.clamp(0.0, 1.0),
            clip_rect,
            clip_content_y_range: clip_range,
        }
    }

    #[must_use]
    pub fn active_collapsing_rows(&self, desc: &TreeViewDesc) -> Vec<TreeCollapsingRowLayout> {
        if self.subtree_transitions.is_empty() {
            return Vec::new();
        }
        let rh = desc.row_height;
        let scroll_desc = self.effective_scroll_desc(desc);
        let clamped_scroll_y = scroll_desc.clamp_offset(self.scroll.offset()).y;
        let active_parents = self.active_effect_parent_indices();
        let mut out = Vec::new();

        for (&parent_id, transition) in &self.subtree_transitions {
            if transition.expanding || transition.collapsing_snapshot.is_empty() {
                continue;
            }
            let Some(parent_idx) = self.order.iter().position(|r| r.id == parent_id) else {
                continue;
            };
            let parent_effect = self.row_render_effect_with_parents(
                desc,
                parent_idx,
                rh,
                clamped_scroll_y,
                &active_parents,
            );
            let parent_bottom_content =
                self.item_y_with_row_height(parent_idx, rh) + rh + parent_effect.y_offset;
            let h = transition.capped_height * transition.height_progress();
            let clip_range = (parent_bottom_content, parent_bottom_content + h);
            let clip_rect = Rect::new(
                desc.rect.origin.x,
                desc.rect.origin.y + clip_range.0 - clamped_scroll_y,
                desc.rect.size.x,
                h.max(0.0),
            );
            let opacity = transition.fade_progress();
            for (idx, snap_row) in transition.collapsing_snapshot.iter().enumerate() {
                let content_y = parent_bottom_content + idx as f32 * rh;
                let y = desc.rect.origin.y + content_y - clamped_scroll_y;
                let rect = Rect::new(desc.rect.origin.x, y, desc.rect.size.x, rh);
                if rect.origin.y > desc.rect.max().y || rect.max().y < desc.rect.origin.y {
                    continue;
                }
                out.push(TreeCollapsingRowLayout {
                    parent_id,
                    row: snap_row.row,
                    label: snap_row.label.clone(),
                    icon: snap_row.icon.clone(),
                    options: snap_row.options.clone(),
                    content_y,
                    rect,
                    opacity,
                    clip_content_y_range: clip_range,
                    clip_rect,
                });
            }
        }
        out
    }

    #[must_use]
    pub fn active_skeleton_rows(&self, desc: &TreeViewDesc) -> Vec<TreeSkeletonRowLayout> {
        if self.loading_gates.is_empty() {
            return Vec::new();
        }
        let rh = desc.row_height;
        let scroll_desc = self.effective_scroll_desc(desc);
        let clamped_scroll_y = scroll_desc.clamp_offset(self.scroll.offset()).y;
        let active_parents = self.active_effect_parent_indices();
        let mut out = Vec::new();

        for (&parent_id, gate) in &self.loading_gates {
            if !gate.show_placeholder() {
                continue;
            }
            let Some(parent_idx) = self.order.iter().position(|r| r.id == parent_id) else {
                continue;
            };
            let parent_row = self.order[parent_idx];
            let parent_effect = self.row_render_effect_with_parents(
                desc,
                parent_idx,
                rh,
                clamped_scroll_y,
                &active_parents,
            );
            let parent_bottom_content =
                self.item_y_with_row_height(parent_idx, rh) + rh + parent_effect.y_offset;
            let opacity = gate.placeholder_opacity();
            let depth = parent_row.depth.saturating_add(1);
            let skeleton_state = *gate.skeleton_state();

            for (index, &width_ratio) in TREE_LOADING_SKELETON_WIDTH_RATIOS.iter().enumerate() {
                let content_y = parent_bottom_content + index as f32 * rh;
                let y = desc.rect.origin.y + content_y - clamped_scroll_y;
                let rect = Rect::new(desc.rect.origin.x, y, desc.rect.size.x, rh);
                if rect.origin.y > desc.rect.max().y || rect.max().y < desc.rect.origin.y {
                    continue;
                }
                out.push(TreeSkeletonRowLayout {
                    parent_id,
                    index,
                    depth,
                    content_y,
                    rect,
                    width_ratio,
                    opacity,
                    skeleton_state,
                });
            }
        }
        out
    }

    fn estimate_row_width_with_policy(
        &self,
        row: TreeRow,
        indent: f32,
        policy: TreeIndentPolicy,
    ) -> f32 {
        if let Some(&w) = self.row_widths.get(&row.id) {
            return w.max(0.0);
        }
        let has_icon = self.row_icons.contains_key(&row.id);
        let base = policy.indent_px(row.depth, indent)
            + 32.0
            + policy.depth_badge_reserve(row.depth)
            + if has_icon {
                TREE_ICON_SIZE + TREE_ICON_GAP
            } else {
                0.0
            };
        let font_size = if self.row_height() <= TREE_ROW_DENSE + 0.5 {
            TREE_FONT_SIZE_DENSE
        } else {
            TREE_FONT_SIZE
        };
        let label_w = if let Some(spans) = self.row_label_spans.get(&row.id) {
            let estimated: f32 = spans
                .iter()
                .map(|s| estimate_text_width(&s.text, font_size))
                .sum();
            estimated.max(TREE_MIN_LABEL_WIDTH)
        } else if let Some(label) = self.row_labels.get(&row.id) {
            estimate_text_width(label, font_size).max(TREE_MIN_LABEL_WIDTH)
        } else {
            TREE_MIN_LABEL_WIDTH
        };
        let mut trailing_w = 16.0;
        if let Some(badge) = self.row_trailing_badges.get(&row.id) {
            trailing_w += estimate_text_width(&badge.text, TREE_FONT_SIZE_DENSE) + 18.0;
        }
        if let Some((sec, _)) = self.row_secondary_texts.get(&row.id) {
            trailing_w += estimate_text_width(sec, TREE_FONT_SIZE_DENSE) + 12.0;
        }
        if let Some(dots) = self.row_status_dots.get(&row.id) {
            trailing_w += dots.len() as f32 * 10.0 + 4.0;
        }
        if self.row_trailing_icons.contains_key(&row.id) {
            trailing_w += TREE_TRAILING_ICON_INSET + TREE_TRAILING_ICON_SIZE + TREE_ICON_GAP;
        }
        base + label_w + trailing_w
    }

    fn recompute_max_row_width(&mut self) {
        let indent = self.cached_indent;
        let policy = self.cached_indent_policy;
        let mut max_w = 0.0f32;
        for &row in &self.order {
            let w = self.estimate_row_width_with_policy(row, indent, policy);
            if w > max_w {
                max_w = w;
            }
        }
        self.cached_max_row_width = max_w;
        self.row_width_dirty = false;
    }

    pub fn set_row_width(&mut self, occurrence_key: u64, width: f32) {
        let w = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        self.row_widths.insert(occurrence_key, w);
        self.row_width_dirty = true;
        if w > self.cached_max_row_width {
            self.cached_max_row_width = w;
        }
    }

    pub fn clear_row_widths(&mut self) {
        self.row_widths.clear();
        self.recompute_max_row_width();
    }

    #[must_use]
    pub fn is_row_label_truncated(&self, occurrence_key: u64) -> bool {
        self.truncated_row_labels.contains(&occurrence_key)
    }

    pub fn set_row_label_truncated(&mut self, occurrence_key: u64, truncated: bool) {
        if truncated {
            self.truncated_row_labels.insert(occurrence_key);
        } else {
            self.truncated_row_labels.remove(&occurrence_key);
        }
    }

    pub fn replace_truncated_row_labels(&mut self, rows: impl IntoIterator<Item = u64>) {
        self.truncated_row_labels.clear();
        self.truncated_row_labels.extend(rows);
    }

    pub fn clear_truncated_row_labels(&mut self) {
        self.truncated_row_labels.clear();
    }

    pub fn set_content_width(&mut self, width: f32) {
        self.explicit_content_width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
    }

    #[must_use]
    pub fn content_width(&self) -> f32 {
        let base_w = if self.row_width_dirty {
            self.order
                .iter()
                .copied()
                .map(|r| {
                    self.estimate_row_width_with_policy(
                        r,
                        self.cached_indent,
                        self.cached_indent_policy,
                    )
                })
                .fold(0.0f32, f32::max)
        } else {
            self.cached_max_row_width
        };
        base_w.max(self.explicit_content_width)
    }

    #[must_use]
    pub fn content_width_for_desc(&self, desc: &TreeViewDesc) -> f32 {
        if !desc.horizontal_scroll {
            return desc.rect.size.x;
        }
        let base_w = if !self.row_width_dirty
            && (desc.indent - self.cached_indent).abs() <= f32::EPSILON
            && desc.indent_policy == self.cached_indent_policy
        {
            self.cached_max_row_width
        } else {
            self.order
                .iter()
                .copied()
                .map(|r| self.estimate_row_width_with_policy(r, desc.indent, desc.indent_policy))
                .fold(0.0f32, f32::max)
        };
        base_w.max(self.explicit_content_width).max(desc.rect.size.x)
    }

    #[must_use]
    pub const fn has_pending_reveal(&self) -> bool {
        self.pending_reveal.is_some()
    }

    pub fn clear_pending_reveal(&mut self) {
        self.pending_reveal = None;
    }

    fn find_ancestor_path<F>(
        target_id: u64,
        roots: &[TreeRow],
        children_of: &F,
    ) -> Option<Vec<u64>>
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let mut visited = FxHashSet::default();
        let mut path: Vec<u64> = Vec::new();
        let mut stack: Vec<(u64, usize)> = roots.iter().rev().map(|r| (r.id, 0)).collect();
        while let Some((id, depth_len)) = stack.pop() {
            path.truncate(depth_len);
            if id == target_id {
                return Some(path);
            }
            if !visited.insert(id) {
                continue;
            }
            let children = children_of(id);
            if !children.is_empty() {
                path.push(id);
                let next_len = path.len();
                for child in children.into_iter().rev() {
                    stack.push((child.id, next_len));
                }
            }
        }
        None
    }

    fn find_siblings_in_tree<F>(
        target_id: u64,
        roots: &[TreeRow],
        children_of: &F,
    ) -> Option<Vec<TreeRow>>
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        if roots.iter().any(|r| r.id == target_id) {
            return Some(roots.to_vec());
        }
        let mut visited = FxHashSet::default();
        let mut stack: Vec<u64> = roots.iter().rev().map(|r| r.id).collect();
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            let children = children_of(id);
            if children.iter().any(|c| c.id == target_id) {
                return Some(children);
            }
            for child in children.into_iter().rev() {
                stack.push(child.id);
            }
        }
        None
    }

    fn find_row_in_tree<F>(
        target_id: u64,
        roots: &[TreeRow],
        children_of: &F,
    ) -> Option<TreeRow>
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let mut visited = FxHashSet::default();
        let mut stack: Vec<TreeRow> = roots.iter().rev().copied().collect();
        while let Some(row) = stack.pop() {
            if row.id == target_id {
                return Some(row);
            }
            if !visited.insert(row.id) {
                continue;
            }
            for child in children_of(row.id).into_iter().rev() {
                stack.push(child);
            }
        }
        None
    }

    #[must_use]
    pub fn max_depth<F>(&self, roots: &[TreeRow], children_of: F) -> u16
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        if roots.is_empty() {
            return 0;
        }
        let mut visited = FxHashSet::default();
        let mut max_d = 0u16;
        let mut stack: Vec<(u64, u16)> = roots.iter().rev().map(|r| (r.id, 0)).collect();
        while let Some((id, d)) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            if d > max_d {
                max_d = d;
            }
            let next_d = d.saturating_add(1);
            for child in children_of(id).into_iter().rev() {
                stack.push((child.id, next_d));
            }
        }
        max_d
    }

    pub fn expand_all<F>(&mut self, roots: &[TreeRow], children_of: F) -> usize
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let mut changed = 0usize;
        let mut visited = FxHashSet::default();
        let mut stack: Vec<TreeRow> = roots.iter().rev().copied().collect();
        while let Some(row) = stack.pop() {
            if !visited.insert(row.id) {
                continue;
            }
            let children = children_of(row.id);
            let expandable = (row.has_children && row.is_loaded) || !children.is_empty();
            if expandable && !self.tree.is_expanded(row.id) {
                self.tree.set_expanded(row.id, true);
                changed += 1;
            }
            for child in children.into_iter().rev() {
                stack.push(child);
            }
        }
        self.rebuild(roots, children_of);
        self.snap_all_animations();
        changed
    }

    pub fn collapse_all<F>(&mut self, roots: &[TreeRow], children_of: F) -> usize
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let mut changed = 0usize;
        let mut visited = FxHashSet::default();
        let mut stack: Vec<u64> = roots.iter().rev().map(|r| r.id).collect();
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            if self.tree.is_expanded(id) {
                self.tree.set_expanded(id, false);
                self.requested_loads.remove(&id);
                self.loading_gates.remove(&id);
                changed += 1;
            }
            for child in children_of(id).into_iter().rev() {
                stack.push(child.id);
            }
        }
        self.rebuild(roots, children_of);
        self.snap_all_animations();
        changed
    }

    pub fn expand_subtree<F>(&mut self, id: u64, roots: &[TreeRow], children_of: F) -> usize
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let Some(root_row) = Self::find_row_in_tree(id, roots, &children_of) else {
            return 0;
        };
        let mut changed = 0usize;
        let mut visited = FxHashSet::default();
        let mut stack = vec![root_row];
        while let Some(row) = stack.pop() {
            if !visited.insert(row.id) {
                continue;
            }
            let children = children_of(row.id);
            let expandable = (row.has_children && row.is_loaded) || !children.is_empty();
            if expandable && !self.tree.is_expanded(row.id) {
                self.tree.set_expanded(row.id, true);
                changed += 1;
            }
            for child in children.into_iter().rev() {
                stack.push(child);
            }
        }
        self.rebuild(roots, children_of);
        self.snap_all_animations();
        changed
    }

    pub fn collapse_subtree<F>(&mut self, id: u64, roots: &[TreeRow], children_of: F) -> usize
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let Some(root_row) = Self::find_row_in_tree(id, roots, &children_of) else {
            return 0;
        };
        let mut changed = 0usize;
        let mut visited = FxHashSet::default();
        let mut stack = vec![root_row.id];
        while let Some(cur) = stack.pop() {
            if !visited.insert(cur) {
                continue;
            }
            if self.tree.is_expanded(cur) {
                self.tree.set_expanded(cur, false);
                self.requested_loads.remove(&cur);
                self.loading_gates.remove(&cur);
                changed += 1;
            }
            for child in children_of(cur).into_iter().rev() {
                stack.push(child.id);
            }
        }
        self.rebuild(roots, children_of);
        self.snap_all_animations();
        changed
    }

    pub fn expand_siblings<F>(&mut self, id: u64, roots: &[TreeRow], children_of: F) -> usize
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let Some(siblings) = Self::find_siblings_in_tree(id, roots, &children_of) else {
            return 0;
        };
        let mut changed = 0usize;
        for sib in siblings {
            let expandable = (sib.has_children && sib.is_loaded) || !children_of(sib.id).is_empty();
            if expandable && !self.tree.is_expanded(sib.id) {
                self.tree.set_expanded(sib.id, true);
                changed += 1;
            }
        }
        self.rebuild(roots, children_of);
        self.snap_all_animations();
        changed
    }

    pub fn collapse_siblings<F>(&mut self, id: u64, roots: &[TreeRow], children_of: F) -> usize
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let Some(siblings) = Self::find_siblings_in_tree(id, roots, &children_of) else {
            return 0;
        };
        let mut changed = 0usize;
        for sib in siblings {
            if self.tree.is_expanded(sib.id) {
                self.tree.set_expanded(sib.id, false);
                self.requested_loads.remove(&sib.id);
                self.loading_gates.remove(&sib.id);
                changed += 1;
            }
        }
        self.rebuild(roots, children_of);
        self.snap_all_animations();
        changed
    }

    pub fn expand_to_depth<F>(&mut self, target_depth: u16, roots: &[TreeRow], children_of: F) -> usize
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let mut changed = 0usize;
        let mut visited = FxHashSet::default();
        let mut stack: Vec<(TreeRow, u16)> = roots.iter().rev().map(|&r| (r, 0)).collect();
        while let Some((row, d)) = stack.pop() {
            if !visited.insert(row.id) {
                continue;
            }
            let children = children_of(row.id);
            let expandable = (row.has_children && row.is_loaded) || !children.is_empty();
            let should_expand = d < target_depth && expandable;
            if self.tree.is_expanded(row.id) != should_expand {
                self.tree.set_expanded(row.id, should_expand);
                if !should_expand {
                    self.requested_loads.remove(&row.id);
                    self.loading_gates.remove(&row.id);
                }
                changed += 1;
            }
            let next_d = d.saturating_add(1);
            for child in children.into_iter().rev() {
                stack.push((child, next_d));
            }
        }
        self.rebuild(roots, children_of);
        self.snap_all_animations();
        changed
    }

    pub fn expand_subtree_to_depth<F>(
        &mut self,
        id: u64,
        rel_depth: u16,
        roots: &[TreeRow],
        children_of: F,
    ) -> usize
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let Some(root_row) = Self::find_row_in_tree(id, roots, &children_of) else {
            return 0;
        };
        let mut changed = 0usize;
        let mut visited = FxHashSet::default();
        let mut stack: Vec<(TreeRow, u16)> = vec![(root_row, 0)];
        while let Some((row, rel)) = stack.pop() {
            if !visited.insert(row.id) {
                continue;
            }
            let children = children_of(row.id);
            let expandable = (row.has_children && row.is_loaded) || !children.is_empty();
            let should_expand = rel < rel_depth && expandable;
            if self.tree.is_expanded(row.id) != should_expand {
                self.tree.set_expanded(row.id, should_expand);
                if !should_expand {
                    self.requested_loads.remove(&row.id);
                    self.loading_gates.remove(&row.id);
                }
                changed += 1;
            }
            let next_rel = rel.saturating_add(1);
            for child in children.into_iter().rev() {
                stack.push((child, next_rel));
            }
        }
        self.rebuild(roots, children_of);
        self.snap_all_animations();
        changed
    }

    pub fn reveal_node<F>(
        &mut self,
        occurrence_key: u64,
        roots: &[TreeRow],
        children_of: F,
        options: TreeRevealOptions,
    ) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let mut needs_rebuild = false;
        if !self.order.iter().any(|r| r.id == occurrence_key) {
            let Some(ancestors) = Self::find_ancestor_path(occurrence_key, roots, &children_of)
            else {
                return false;
            };
            for anc in ancestors {
                if !self.tree.is_expanded(anc) {
                    self.tree.set_expanded(anc, true);
                    self.chevron_animations.remove(&anc);
                    self.subtree_transitions.remove(&anc);
                    self.pending_expand_transitions.remove(&anc);
                    needs_rebuild = true;
                }
            }
        }
        if needs_rebuild {
            self.rebuild(roots, children_of);
            self.snap_all_animations();
        }
        let Some(item) = self.order.iter().position(|r| r.id == occurrence_key) else {
            return false;
        };
        if self.viewport_height <= 0.0 {
            self.pending_reveal = Some(PendingReveal {
                occurrence_key,
                options,
            });
            return true;
        }
        self.pending_reveal = None;
        self.reveal_with_options(item, options);
        true
    }

    pub fn apply_context_action<F>(
        &mut self,
        action: TreeViewContextAction,
        target_id: u64,
        roots: &[TreeRow],
        children_of: F,
    ) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        match action {
            TreeViewContextAction::ExpandNode => {
                self.set_expanded(target_id, true, roots, children_of)
            }
            TreeViewContextAction::CollapseNode => {
                self.set_expanded(target_id, false, roots, children_of)
            }
            TreeViewContextAction::ExpandSiblings => {
                self.expand_siblings(target_id, roots, children_of) > 0
            }
            TreeViewContextAction::CollapseSiblings => {
                self.collapse_siblings(target_id, roots, children_of) > 0
            }
            TreeViewContextAction::ExpandSubtree => {
                self.expand_subtree(target_id, roots, children_of) > 0
            }
            TreeViewContextAction::CollapseSubtree => {
                self.collapse_subtree(target_id, roots, children_of) > 0
            }
            TreeViewContextAction::ExpandAll => self.expand_all(roots, children_of) > 0,
            TreeViewContextAction::CollapseAll => self.collapse_all(roots, children_of) > 0,
            TreeViewContextAction::ExpandToDepth(depth) => {
                self.expand_to_depth(depth, roots, children_of) > 0
            }
        }
    }

    pub fn toggle_expanded<F>(&mut self, id: u64, roots: &[TreeRow], children_of: F) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let expanded = self.tree.is_expanded(id);
        self.set_expanded(id, !expanded, roots, children_of)
    }

    pub fn set_row_trailing_actions(&mut self, occurrence_key: u64, actions: Vec<TreeRowAction>) {
        if actions.is_empty() {
            self.row_trailing_actions.remove(&occurrence_key);
        } else {
            self.row_trailing_actions.insert(occurrence_key, actions);
        }
        self.row_width_dirty = true;
    }

    #[must_use]
    pub fn row_trailing_actions(&self, occurrence_key: u64) -> &[TreeRowAction] {
        self.row_trailing_actions
            .get(&occurrence_key)
            .map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub const fn selection_anchor(&self) -> Option<u64> {
        self.selection_anchor
    }

    #[must_use]
    pub fn selected_ids_ordered(&self) -> Vec<u64> {
        self.order
            .iter()
            .filter(|row| self.selected.contains(&row.id))
            .map(|row| row.id)
            .collect()
    }

    pub fn select(&mut self, id: u64, additive: bool) -> bool {
        let modifiers = if additive {
            TreeSelectionModifiers::CTRL
        } else {
            TreeSelectionModifiers::NONE
        };
        self.select_with_modifiers(id, modifiers)
    }

    pub fn select_with_modifiers(&mut self, id: u64, modifiers: TreeSelectionModifiers) -> bool {
        let changed = if modifiers.shift {
            let anchor_id = self
                .selection_anchor
                .filter(|anchor| self.order.iter().any(|r| r.id == *anchor))
                .or_else(|| {
                    self.focused
                        .filter(|focused| self.order.iter().any(|r| r.id == *focused))
                })
                .unwrap_or(id);

            if let (Some(a_idx), Some(b_idx)) = (
                self.order.iter().position(|r| r.id == anchor_id),
                self.order.iter().position(|r| r.id == id),
            ) {
                let (lo, hi) = if a_idx <= b_idx {
                    (a_idx, b_idx)
                } else {
                    (b_idx, a_idx)
                };
                let mut next = if modifiers.ctrl {
                    self.selected.clone()
                } else {
                    FxHashSet::default()
                };
                for row in &self.order[lo..=hi] {
                    next.insert(row.id);
                }
                let changed = next != self.selected;
                self.selected = next;
                if self.selection_anchor.is_none() {
                    self.selection_anchor = Some(anchor_id);
                }
                changed
            } else {
                let changed = self.selected.len() != 1 || !self.selected.contains(&id);
                self.selected.clear();
                self.selected.insert(id);
                self.selection_anchor = Some(id);
                changed
            }
        } else if modifiers.ctrl {
            if self.selected.contains(&id) {
                self.selected.remove(&id);
            } else {
                self.selected.insert(id);
            }
            self.selection_anchor = Some(id);
            true
        } else {
            let changed = self.selected.len() != 1 || !self.selected.contains(&id);
            self.selected.clear();
            self.selected.insert(id);
            self.selection_anchor = Some(id);
            changed
        };

        self.focused = Some(id);
        if !modifiers.ctrl
            && !modifiers.shift
            && let Some(pos) = self.order.iter().position(|row| row.id == id)
        {
            self.reveal(pos);
        }
        if changed {
            let mut selected: Vec<u64> = self.selected.iter().copied().collect();
            selected.sort_unstable();
            self.pending_events
                .push(TreeViewEvent::SelectionChanged { selected });
        }
        changed
    }

    pub fn handle_trailing_action_hit(&mut self, hit_node: u64) -> Option<(u64, u32)> {
        let mut matched: Option<(u64, u64, u32)> = None;
        for row in &self.order {
            if let Some(actions) = self.row_trailing_actions.get(&row.id) {
                for (action_idx, action) in actions.iter().enumerate() {
                    if tree_trailing_action_node(row.id, action_idx) == hit_node {
                        matched = Some((row.id, row.logical_id, action.action_id));
                        break;
                    }
                }
            }
            if matched.is_some() {
                break;
            }
        }
        let (occurrence_key, logical_id, action_id) = matched?;
        self.pending_events
            .push(TreeViewEvent::TrailingActionClicked {
                occurrence_key,
                logical_id,
                action_id,
            });
        Some((occurrence_key, action_id))
    }

    pub fn handle_row_hit_click<F>(
        &mut self,
        hit_node: u64,
        modifiers: TreeSelectionModifiers,
        double_click: bool,
        roots: &[TreeRow],
        children_of: F,
    ) -> TreeHitClickOutcome
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        if let Some((occurrence_key, action_id)) = self.handle_trailing_action_hit(hit_node) {
            return TreeHitClickOutcome::TrailingAction {
                occurrence_key,
                action_id,
            };
        }

        for row in &self.order {
            if tree_toggle_node(row.id) == hit_node {
                let row_id = row.id;
                self.toggle_expanded(row_id, roots, children_of);
                return TreeHitClickOutcome::ToggledExpand {
                    occurrence_key: row_id,
                };
            }
        }

        if self.order.iter().any(|row| row.id == hit_node) {
            self.select_with_modifiers(hit_node, modifiers);
            let activated = if double_click && !modifiers.ctrl && !modifiers.shift {
                self.activate(hit_node)
            } else {
                false
            };
            return TreeHitClickOutcome::RowSelected {
                occurrence_key: hit_node,
                activated,
            };
        }

        TreeHitClickOutcome::Ignored
    }

    pub fn activate(&mut self, occurrence_key: u64) -> bool {
        let Some(row) = self.row(occurrence_key) else {
            return false;
        };
        self.pending_events.push(TreeViewEvent::Activated {
            occurrence_key,
            logical_id: row.logical_id,
        });
        true
    }

    pub fn request_context_menu(&mut self, occurrence_key: u64, screen_pos: [i32; 2]) -> bool {
        let Some(row) = self.row(occurrence_key) else {
            return false;
        };
        self.pending_events
            .push(TreeViewEvent::ContextMenuRequested {
                occurrence_key,
                logical_id: row.logical_id,
                screen_pos,
            });
        true
    }

    pub fn clear_selection(&mut self) {
        if !self.selected.is_empty() {
            self.selected.clear();
            self.pending_events.push(TreeViewEvent::SelectionChanged {
                selected: Vec::new(),
            });
        }
    }

    pub fn focus_step(&mut self, delta: isize) -> bool {
        if self.order.is_empty() {
            return false;
        }
        let current = self
            .focused
            .and_then(|id| self.order.iter().position(|row| row.id == id))
            .unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, self.order.len() as isize - 1) as usize;
        let id = self.order[next].id;
        self.select(id, false);
        self.reveal(next);
        true
    }

    pub fn focus_page(&mut self, direction: isize) -> bool {
        if self.order.is_empty() || direction == 0 {
            return false;
        }
        let rh = self.row_height().max(1.0);
        let page_rows = if self.viewport_height > 0.0 {
            (self.viewport_height / rh).floor().max(1.0) as isize
        } else {
            10
        };
        self.focus_step(direction.signum() * page_rows)
    }

    pub fn focus_parent_or_collapse<F>(&mut self, roots: &[TreeRow], children_of: F) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let Some(id) = self.focused else {
            return false;
        };
        if self.tree.is_expanded(id) {
            return self.set_expanded(id, false, roots, children_of);
        }
        let Some(parent) = self.parent_of(id) else {
            return false;
        };
        self.select(parent, false);
        let position = self
            .order
            .iter()
            .position(|row| row.id == parent)
            .unwrap_or(0);
        self.reveal(position);
        true
    }

    pub fn expand_or_first_child<F>(&mut self, roots: &[TreeRow], children_of: F) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        let Some(id) = self.focused else {
            return false;
        };
        let Some(row) = self.row(id) else {
            return false;
        };
        if !row.has_children {
            return false;
        }
        if !self.tree.is_expanded(id) {
            return self.set_expanded(id, true, roots, children_of);
        }
        if !row.is_loaded {
            return self.request_expand(id);
        }
        let position = self.order.iter().position(|row| row.id == id).unwrap_or(0);
        if let Some(child) = self.order.get(position + 1).copied() {
            if self.parent_of(child.id) == Some(id) {
                self.select(child.id, false);
                self.reveal(position + 1);
                return true;
            }
        }
        false
    }

    pub fn focus_first(&mut self) -> bool {
        let Some(first) = self.order.first().copied() else {
            return false;
        };
        self.select(first.id, false);
        self.reveal(0);
        true
    }

    pub fn focus_last(&mut self) -> bool {
        let Some(last) = self.order.last().copied() else {
            return false;
        };
        let last_index = self.order.len() - 1;
        self.select(last.id, false);
        self.reveal(last_index);
        true
    }

    pub fn handle_command<F>(
        &mut self,
        id: &unbound_input::CommandId,
        roots: &[TreeRow],
        children_of: F,
    ) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        if self.renaming.is_some() {
            return false;
        }
        let cmd = id.as_str();
        if cmd == unbound_input::commands::builtin_commands::NAV_DOWN {
            self.focus_step(1)
        } else if cmd == unbound_input::commands::builtin_commands::NAV_UP {
            self.focus_step(-1)
        } else if cmd == unbound_input::commands::builtin_commands::NAV_HOME {
            self.focus_first()
        } else if cmd == unbound_input::commands::builtin_commands::NAV_END {
            self.focus_last()
        } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_UP {
            self.focus_page(-1)
        } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_DOWN {
            self.focus_page(1)
        } else if cmd == unbound_input::commands::builtin_commands::TREE_EXPAND
            || cmd == unbound_input::commands::builtin_commands::NAV_RIGHT
        {
            self.expand_or_first_child(roots, children_of)
        } else if cmd == unbound_input::commands::builtin_commands::TREE_COLLAPSE
            || cmd == unbound_input::commands::builtin_commands::NAV_LEFT
        {
            self.focus_parent_or_collapse(roots, children_of)
        } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
            self.focused.is_some_and(|row_id| self.activate(row_id))
        } else {
            false
        }
    }

    pub fn handle_key<F>(
        &mut self,
        chord: &unbound_input::KeyChord,
        roots: &[TreeRow],
        children_of: F,
    ) -> bool
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        if self.renaming.is_some() || chord.ctrl || chord.alt || chord.meta {
            return false;
        }
        if chord.key == unbound_input::KeyName::Named("Escape") && !chord.shift {
            return self.cancel_reorder_drag();
        }
        match chord.key {
            unbound_input::KeyName::Named("ArrowDown") => self.focus_step(1),
            unbound_input::KeyName::Named("ArrowUp") => self.focus_step(-1),
            unbound_input::KeyName::Named("Home") => self.focus_first(),
            unbound_input::KeyName::Named("End") => self.focus_last(),
            unbound_input::KeyName::Named("PageUp") => self.focus_page(-1),
            unbound_input::KeyName::Named("PageDown") => self.focus_page(1),
            unbound_input::KeyName::Named("ArrowRight") => {
                self.expand_or_first_child(roots, children_of)
            }
            unbound_input::KeyName::Named("ArrowLeft") => {
                self.focus_parent_or_collapse(roots, children_of)
            }
            unbound_input::KeyName::Named("Enter" | "Space")
            | unbound_input::KeyName::Char(' ') => self.focused.is_some_and(|id| self.activate(id)),
            _ => false,
        }
    }

    pub fn begin_rename(&mut self, id: u64, current: impl Into<String>) -> bool {
        if self.row(id).is_none() {
            return false;
        }
        let mut editor = TextEditState::new();
        editor.set_text(current);
        self.renaming = Some((id, editor));
        self.focused = Some(id);
        true
    }

    #[must_use]
    pub fn rename_editor(&self) -> Option<&TextEditState> {
        self.renaming.as_ref().map(|(_, editor)| editor)
    }

    pub fn finish_rename(&mut self) -> Option<(u64, String)> {
        self.renaming
            .take()
            .map(|(id, editor)| (id, editor.text().to_owned()))
    }

    pub fn cancel_rename(&mut self) {
        self.renaming = None;
    }

    #[must_use]
    pub fn divider_count_up_to(&self, item: usize) -> usize {
        if self.divider_prefix_sums.is_empty() {
            return 0;
        }
        let end = item.min(self.divider_prefix_sums.len() - 1);
        self.divider_prefix_sums[end] as usize
    }

    #[must_use]
    pub fn total_divider_count(&self) -> usize {
        self.divider_prefix_sums.last().copied().unwrap_or(0) as usize
    }

    #[must_use]
    pub fn item_y(&self, item: usize) -> f32 {
        self.item_y_with_row_height(item, self.row_height())
    }

    #[must_use]
    pub fn item_y_with_row_height(&self, item: usize, row_height: f32) -> f32 {
        item as f32 * row_height + self.divider_count_up_to(item) as f32 * TREE_DIVIDER_HEIGHT
    }

    #[must_use]
    pub fn content_height_with_row_height(&self, row_height: f32) -> f32 {
        self.order.len() as f32 * row_height
            + self.total_divider_count() as f32 * TREE_DIVIDER_HEIGHT
    }

    fn effective_scroll_desc(&self, desc: &TreeViewDesc) -> ScrollViewDesc {
        if desc.horizontal_scroll {
            let content_w = self.content_width_for_desc(desc);
            let mut sd = ScrollViewDesc::new(
                desc.rect,
                unbound_math::Vec2::new(
                    content_w,
                    self.content_height_with_row_height(desc.row_height),
                ),
            );
            sd.axis = ScrollAxis::Both;
            sd
        } else {
            ScrollViewDesc::new(
                desc.rect,
                unbound_math::Vec2::new(
                    desc.rect.size.x,
                    self.content_height_with_row_height(desc.row_height),
                ),
            )
        }
    }

    pub fn reveal(&mut self, item: usize) {
        self.reveal_with_options(item, TreeRevealOptions::default());
    }

    pub fn reveal_with_options(&mut self, item: usize, options: TreeRevealOptions) {
        let Some(row) = self.order.get(item).copied() else {
            return;
        };
        if self.viewport_height <= 0.0 {
            self.pending_reveal = Some(PendingReveal {
                occurrence_key: row.id,
                options,
            });
            return;
        }
        let rh = self.row_height();
        let content_h = self.content_height_with_row_height(rh);
        let vp_w = if self.horizontal_scroll_enabled && self.viewport_width > 0.0 {
            self.viewport_width
        } else {
            1.0
        };
        let content_w = if self.horizontal_scroll_enabled && self.viewport_width > 0.0 {
            self.content_width().max(vp_w)
        } else {
            vp_w
        };
        let mut scroll_desc = ScrollViewDesc::new(
            Rect::new(0.0, 0.0, vp_w, self.viewport_height),
            Vec2::new(content_w, content_h),
        );
        if self.horizontal_scroll_enabled {
            scroll_desc.axis = ScrollAxis::Both;
        }
        self.apply_reveal_for_row(
            item,
            row,
            rh,
            self.cached_indent,
            self.cached_indent_policy,
            &scroll_desc,
            options,
        );
    }

    pub fn ensure_row_horizontally_visible(
        &mut self,
        desc: &TreeViewDesc,
        occurrence_key: u64,
        behavior: ScrollBehavior,
    ) -> bool {
        if !desc.horizontal_scroll || !desc.rect.size.x.is_finite() || desc.rect.size.x <= 0.0 {
            return false;
        }
        let Some(row) = self.order.iter().copied().find(|r| r.id == occurrence_key) else {
            return false;
        };
        let scroll_desc = self.effective_scroll_desc(desc);
        let current = self.scroll.offset();
        let vp_w = desc.rect.size.x;
        let row_left = desc.indent_for_depth(row.depth) + 14.0;
        let desired_left = (row_left - TREE_REVEAL_HORIZONTAL_MARGIN).max(0.0);
        let row_right = self
            .estimate_row_width_with_policy(row, desc.indent, desc.indent_policy)
            .max(row_left + TREE_MIN_LABEL_WIDTH);
        let span_width = row_right - desired_left;

        let target_x = if span_width <= vp_w {
            if row_left < current.x {
                desired_left
            } else if row_right > current.x + vp_w {
                row_right - vp_w
            } else {
                current.x
            }
        } else {
            let lead_end = (row_left + TREE_MIN_LABEL_WIDTH).min(row_right);
            if row_left < current.x || lead_end > current.x + vp_w {
                desired_left
            } else {
                current.x
            }
        };

        let clamped = scroll_desc.clamp_offset(Vec2::new(target_x, current.y));
        if (clamped.x - current.x).abs() <= f32::EPSILON {
            return false;
        }
        match behavior {
            ScrollBehavior::Instant => self.scroll.jump_to(&scroll_desc, clamped),
            ScrollBehavior::Smooth => self.scroll.scroll_to(&scroll_desc, clamped),
        }
        true
    }

    #[expect(clippy::too_many_arguments)]
    fn apply_reveal_for_row(
        &mut self,
        item: usize,
        row: TreeRow,
        row_height: f32,
        indent: f32,
        indent_policy: TreeIndentPolicy,
        scroll_desc: &ScrollViewDesc,
        options: TreeRevealOptions,
    ) {
        let vp_h = scroll_desc.rect.size.y;
        let current = self.scroll.offset();
        let y = self.item_y_with_row_height(item, row_height);
        let target_y = match options.align {
            RevealAlign::Nearest => {
                if y < current.y {
                    y
                } else if y + row_height > current.y + vp_h {
                    y + row_height - vp_h
                } else {
                    current.y
                }
            }
            RevealAlign::Center => y + row_height * 0.5 - vp_h * 0.5,
            RevealAlign::Top => y,
        };

        let target_x = if scroll_desc.axis.horizontal() && scroll_desc.rect.size.x > 0.0 {
            let indent_offset = indent_policy.indent_px(row.depth, indent);
            let chevron_x = indent_offset + 14.0;
            let desired_left = (chevron_x - TREE_REVEAL_HORIZONTAL_MARGIN).max(0.0);
            let label_lead_end = indent_offset
                + 32.0
                + indent_policy.depth_badge_reserve(row.depth)
                + TREE_MIN_LABEL_WIDTH;
            if chevron_x < current.x + TREE_REVEAL_HORIZONTAL_MARGIN
                || label_lead_end > current.x + scroll_desc.rect.size.x
            {
                desired_left
            } else {
                current.x
            }
        } else {
            0.0
        };

        let target = scroll_desc.clamp_offset(Vec2::new(target_x, target_y));
        if (target.x - current.x).abs() <= f32::EPSILON
            && (target.y - current.y).abs() <= f32::EPSILON
        {
            return;
        }
        match options.behavior {
            ScrollBehavior::Instant => self.scroll.jump_to(scroll_desc, target),
            ScrollBehavior::Smooth => self.scroll.scroll_to(scroll_desc, target),
        }
    }

    #[must_use]
    pub fn row_height(&self) -> f32 {
        self.tree.row_height()
    }

    pub fn set_viewport_height(&mut self, height: f32) {
        self.viewport_height = height.max(0.0);
    }

    pub fn set_viewport_width(&mut self, width: f32) {
        self.viewport_width = width.max(0.0);
    }

    pub fn rows(&mut self, desc: &TreeViewDesc) -> Vec<TreeViewRow> {
        self.set_viewport_height(desc.rect.size.y);
        self.set_viewport_width(desc.rect.size.x);
        self.horizontal_scroll_enabled = desc.horizontal_scroll;
        if self.row_width_dirty
            || (self.cached_indent - desc.indent).abs() > f32::EPSILON
            || self.cached_indent_policy != desc.indent_policy
        {
            self.cached_indent = desc.indent;
            self.cached_indent_policy = desc.indent_policy;
            self.recompute_max_row_width();
        }
        if desc.rect.size.x <= 0.0 || desc.rect.size.y <= 0.0 {
            return Vec::new();
        }
        if let Some(pending) = self.pending_reveal.take()
            && let Some(item) = self.order.iter().position(|r| r.id == pending.occurrence_key)
        {
            let row = self.order[item];
            let sd = self.effective_scroll_desc(desc);
            self.apply_reveal_for_row(
                item,
                row,
                desc.row_height,
                desc.indent,
                desc.indent_policy,
                &sd,
                pending.options,
            );
        }
        let scroll_desc = self.effective_scroll_desc(desc);
        let clamped_scroll_y = scroll_desc.clamp_offset(self.scroll.offset()).y;
        let has_effects = !self.subtree_transitions.is_empty() || !self.loading_gates.is_empty();
        let active_parents = if has_effects {
            self.active_effect_parent_indices()
        } else {
            Vec::new()
        };
        let max_upward_shift = if has_effects {
            self.max_upward_effect_shift(&active_parents)
        } else {
            0.0
        };
        let query_height = desc.rect.size.y + max_upward_shift;
        self.last_window = self.tree.update(clamped_scroll_y, query_height);
        if self.row_dividers_before.is_empty() || self.divider_prefix_sums.is_empty() {
            let mut out = Vec::with_capacity(self.tree.slot_count());
            for slot in 0..self.tree.slot_count() {
                let (Some(row), Some(item)) = (self.tree.row_at(slot), self.tree.slot_item(slot))
                else {
                    continue;
                };
                let effect_dy = if has_effects {
                    self.row_render_effect_with_parents(
                        desc,
                        item,
                        desc.row_height,
                        clamped_scroll_y,
                        &active_parents,
                    )
                    .y_offset
                } else {
                    0.0
                };
                let y = desc.rect.origin.y + self.tree.item_y(item) + effect_dy - clamped_scroll_y;
                let rect = Rect::new(desc.rect.origin.x, y, desc.rect.size.x, desc.row_height);
                if rect.max().y < desc.rect.origin.y || rect.origin.y > desc.rect.max().y {
                    continue;
                }
                out.push(TreeViewRow { row, item, rect });
            }
            return out;
        }

        let origin_y = desc.rect.origin.y;
        let max_y = desc.rect.max().y;
        let row_height = desc.row_height;
        let mut lo = 0usize;
        let mut hi = self.order.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let row_top = mid as f32 * row_height
                + self.divider_prefix_sums[mid] as f32 * TREE_DIVIDER_HEIGHT;
            let y = origin_y + row_top - clamped_scroll_y;
            if y + row_height < origin_y {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }

        let mut out = Vec::with_capacity(desc.visible_capacity() + 4);
        for item in lo..self.order.len() {
            let row_top = item as f32 * row_height
                + self.divider_prefix_sums[item] as f32 * TREE_DIVIDER_HEIGHT;
            let unshifted_y = origin_y + row_top - clamped_scroll_y;
            if unshifted_y > max_y + max_upward_shift {
                break;
            }
            let effect_dy = if has_effects {
                self.row_render_effect_with_parents(
                    desc,
                    item,
                    row_height,
                    clamped_scroll_y,
                    &active_parents,
                )
                .y_offset
            } else {
                0.0
            };
            let y = unshifted_y + effect_dy;
            let rect = Rect::new(desc.rect.origin.x, y, desc.rect.size.x, row_height);
            if rect.max().y < origin_y || rect.origin.y > max_y {
                continue;
            }
            out.push(TreeViewRow {
                row: self.order[item],
                item,
                rect,
            });
        }
        out
    }

    #[must_use]
    pub fn content_height(&self) -> f32 {
        self.content_height_with_row_height(self.row_height())
    }

    pub fn scroll_by(&mut self, desc: &TreeViewDesc, delta: f32) -> bool {
        let scroll_desc = self.effective_scroll_desc(desc);
        self.scroll
            .scroll_by(&scroll_desc, unbound_math::Vec2::new(0.0, delta));
        self.scroll.is_animating()
    }

    pub fn scroll_by_xy(&mut self, desc: &TreeViewDesc, delta: Vec2) -> bool {
        let scroll_desc = self.effective_scroll_desc(desc);
        let eff = if desc.horizontal_scroll {
            delta
        } else {
            Vec2::new(0.0, delta.y)
        };
        self.scroll.scroll_by(&scroll_desc, eff);
        self.scroll.is_animating()
    }

    pub fn advance_with_policy(
        &mut self,
        desc: &TreeViewDesc,
        dt: f32,
        policy: MotionPolicy,
    ) -> bool {
        let scroll_desc = self.effective_scroll_desc(desc);
        let scroll_moving = self.scroll.step_with_policy(&scroll_desc, dt, policy);
        let anim_needs_paint = self.step_animations(dt, policy);
        scroll_moving || anim_needs_paint
    }

    pub fn set_scrollbar_hovered(&mut self, hovered: bool) {
        self.scrollbar_hovered = hovered;
    }

    #[must_use]
    pub fn is_dragging_scrollbar(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    #[must_use]
    pub fn scrollbar_desc(&self, desc: &TreeViewDesc) -> ScrollBarDesc {
        let mut bar = desc.scrollbar_desc(self.content_height(), self.scroll_offset());
        bar.hovered = self.scrollbar_hovered;
        bar.dragging = self.scrollbar_drag.is_some();
        bar
    }

    pub fn reduce_scrollbar_pointer(
        &mut self,
        desc: &TreeViewDesc,
        event: ScrollPointerEvent,
    ) -> bool {
        let scroll_desc = self.effective_scroll_desc(desc);
        match event {
            ScrollPointerEvent::Press(pos) => {
                let bar = self.scrollbar_desc(desc);
                if !bar.is_overflowing() {
                    return false;
                }
                if bar.thumb_rect().contains_point(pos) {
                    self.scrollbar_drag = Some((pos.y, self.scroll_offset()));
                    self.scroll.reveal_scrollbar();
                    return true;
                }
                if let Some(next_y) = bar.jump_offset_for_track_click(pos) {
                    self.scroll.jump_to(&scroll_desc, Vec2::new(0.0, next_y));
                    return true;
                }
                false
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some((start_pointer, start_offset)) = self.scrollbar_drag else {
                    return false;
                };
                let bar = self.scrollbar_desc(desc);
                if !bar.is_overflowing() {
                    return false;
                }
                let next_y = bar.offset_for_drag(start_offset, start_pointer, pos.y);
                self.scroll.jump_to(&scroll_desc, Vec2::new(0.0, next_y));
                true
            }
            ScrollPointerEvent::Release => self.scrollbar_drag.take().is_some(),
        }
    }

    pub fn set_horizontal_scrollbar_hovered(&mut self, hovered: bool) {
        self.h_scrollbar_hovered = hovered;
    }

    #[must_use]
    pub fn is_dragging_horizontal_scrollbar(&self) -> bool {
        self.h_scrollbar_drag.is_some()
    }

    #[must_use]
    pub fn horizontal_scrollbar_desc(&self, desc: &TreeViewDesc) -> ScrollBarDesc {
        let content_w = self.content_width_for_desc(desc);
        let mut bar = desc.horizontal_scrollbar_desc(content_w, self.scroll_offset_x());
        bar.hovered = self.h_scrollbar_hovered;
        bar.dragging = self.h_scrollbar_drag.is_some();
        bar
    }

    pub fn reduce_horizontal_scrollbar_pointer(
        &mut self,
        desc: &TreeViewDesc,
        event: ScrollPointerEvent,
    ) -> bool {
        if !desc.horizontal_scroll {
            return false;
        }
        let scroll_desc = self.effective_scroll_desc(desc);
        let current_y = self.scroll_offset();
        match event {
            ScrollPointerEvent::Press(pos) => {
                let bar = self.horizontal_scrollbar_desc(desc);
                if !bar.is_overflowing() {
                    return false;
                }
                if bar.thumb_rect().contains_point(pos) {
                    self.h_scrollbar_drag = Some((pos.x, self.scroll_offset_x()));
                    self.scroll.reveal_scrollbar();
                    return true;
                }
                if let Some(next_x) = bar.jump_offset_for_track_click(pos) {
                    self.scroll
                        .jump_to(&scroll_desc, Vec2::new(next_x, current_y));
                    return true;
                }
                false
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some((start_pointer, start_offset)) = self.h_scrollbar_drag else {
                    return false;
                };
                let bar = self.horizontal_scrollbar_desc(desc);
                if !bar.is_overflowing() {
                    return false;
                }
                let next_x = bar.offset_for_drag(start_offset, start_pointer, pos.x);
                self.scroll
                    .jump_to(&scroll_desc, Vec2::new(next_x, current_y));
                true
            }
            ScrollPointerEvent::Release => self.h_scrollbar_drag.take().is_some(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeViewTokens {
    pub background: Token,
    pub row: Token,
    pub row_hover: Token,
    pub row_selected: Token,
    pub text: Token,
    pub text_selected: Token,
    pub guide: Token,
    pub arrow: Token,
    pub focus_ring: Token,
    pub drop_target_border: Token,
    pub drop_target_fill: Token,
}

impl TreeViewTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            background: Token::NONE,
            row: Token::NONE,
            row_hover: Token::HOVER,
            row_selected: Token::HOVER,
            text: Token::TEXT_PRIMARY,
            text_selected: Token::TEXT_PRIMARY,
            guide: Token::DIVIDER,
            arrow: Token::TEXT_SECONDARY,
            focus_ring: Token::FOCUS_RING,
            drop_target_border: Token::PRIMARY,
            drop_target_fill: Token::PRIMARY,
        }
    }

    #[must_use]
    pub fn navigation_pane() -> Self {
        Self {
            background: Token::NAV_BG,
            row: Token::NONE,
            row_hover: Token::NAV_HOVER,
            row_selected: Token::NAV_SELECTED,
            text: Token::TEXT_PRIMARY,
            text_selected: Token::TEXT_PRIMARY,
            guide: Token::DIVIDER,
            arrow: Token::TEXT_SECONDARY,
            focus_ring: Token::FOCUS_RING,
            drop_target_border: Token::PRIMARY,
            drop_target_fill: Token::PRIMARY,
        }
    }
}

#[must_use]
pub fn tree_row_depth_badge_rect(
    desc: &TreeViewDesc,
    row_rect: Rect,
    depth: u16,
    scroll_x: f32,
) -> Option<Rect> {
    if !desc.indent_policy.shows_depth_badge(depth) {
        return None;
    }
    let shift = if desc.horizontal_scroll && scroll_x.is_finite() {
        scroll_x.max(0.0)
    } else {
        0.0
    };
    let arrow_x = row_rect.origin.x + desc.indent_for_depth(depth) + 14.0 - shift;
    let badge_w = desc.indent_policy.depth_badge_width(depth);
    let badge_h = (row_rect.size.y - 8.0).clamp(14.0, 18.0);
    let badge_y = row_rect.origin.y + (row_rect.size.y - badge_h) * 0.5;
    Some(Rect::new(arrow_x + 16.0, badge_y, badge_w, badge_h))
}

#[must_use]
fn visible_indent_guide_range(
    desc: &TreeViewDesc,
    rect: Rect,
    depth: u16,
    scroll_x: f32,
) -> std::ops::Range<u16> {
    if !desc.indent_guides || depth == 0 || rect.size.x <= 0.0 {
        return 0..0;
    }
    let indent = desc.indent;
    if !indent.is_finite() || indent <= 0.0 {
        return 0..0;
    }
    match desc.indent_policy {
        TreeIndentPolicy::CappedCompressed => {
            0..depth.min(TREE_INDENT_COMPRESS_CAP_DEPTH)
        }
        TreeIndentPolicy::Linear => {
            let max_depth = usize::from(depth);
            let min_f = ((scroll_x - indent * 0.5) / indent).floor();
            let max_f = ((rect.size.x + scroll_x - indent * 0.5) / indent).ceil();
            if max_f < 0.0 {
                return 0..0;
            }
            let start = if min_f <= 0.0 {
                0usize
            } else {
                (min_f as usize).min(max_depth)
            };
            let raw_end = ((max_f.max(0.0) as usize).saturating_add(1)).min(max_depth);
            let end = raw_end.min(start.saturating_add(TREE_MAX_VISIBLE_INDENT_GUIDES));
            (start as u16)..(end as u16)
        }
    }
}

#[must_use]
pub fn tree_row_label_x(desc: &TreeViewDesc, depth: u16, has_icon: bool) -> f32 {
    let base = desc.rect.origin.x
        + desc.indent_for_depth(depth)
        + 32.0
        + desc.indent_policy.depth_badge_reserve(depth);
    if has_icon {
        base + TREE_ICON_SIZE + TREE_ICON_GAP
    } else {
        base
    }
}

#[must_use]
pub fn tree_row_label_x_with_scroll(
    desc: &TreeViewDesc,
    depth: u16,
    has_icon: bool,
    scroll_x: f32,
) -> f32 {
    let shift = if desc.horizontal_scroll && scroll_x.is_finite() {
        scroll_x.max(0.0)
    } else {
        0.0
    };
    tree_row_label_x(desc, depth, has_icon) - shift
}

#[must_use]
pub fn tree_row_trailing_icon_rect(row_rect: Rect) -> Rect {
    let size = TREE_TRAILING_ICON_SIZE
        .min(row_rect.size.x.max(0.0))
        .min(row_rect.size.y.max(0.0));
    let x = (row_rect.max().x - TREE_TRAILING_ICON_INSET - size).max(row_rect.origin.x);
    let y = row_rect.origin.y + (row_rect.size.y - size) * 0.5;
    Rect::new(x, y, size, size)
}

#[must_use]
pub fn tree_row_label_max_width(
    desc: &TreeViewDesc,
    depth: u16,
    has_icon: bool,
    has_trailing_icon: bool,
) -> f32 {
    let label_x = tree_row_label_x(desc, depth, has_icon);
    let right_reserve = if has_trailing_icon {
        TREE_TRAILING_ICON_INSET + TREE_TRAILING_ICON_SIZE + TREE_ICON_GAP
    } else {
        8.0
    };
    (desc.rect.max().x - label_x - right_reserve).max(0.0)
}

#[must_use]
pub fn tree_row_shortcut_available_width(
    desc: &TreeViewDesc,
    depth: u16,
    has_icon: bool,
    has_trailing_icon: bool,
) -> f32 {
    let total_avail = tree_row_label_max_width(desc, depth, has_icon, has_trailing_icon);
    let reserved_label = TREE_MIN_LABEL_WIDTH.min(total_avail);
    (total_avail - reserved_label - TREE_SHORTCUT_GAP).max(0.0)
}

pub fn tree_row_label_max_width_with_options(
    desc: &TreeViewDesc,
    depth: u16,
    has_icon: bool,
    options: &TreeRowOptions,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> f32 {
    let has_trailing = options.trailing_icon.is_some();
    let total_avail = tree_row_label_max_width(desc, depth, has_icon, has_trailing);
    let Some(spec) = options.shortcut.as_ref().filter(|s| !s.is_empty()) else {
        return total_avail;
    };
    let avail_w = tree_row_shortcut_available_width(desc, depth, has_icon, has_trailing);
    match crate::menu::resolve_trailing_shortcut_slot(
        spec,
        desc.shortcut_dialect,
        KbdSize::Xs,
        avail_w,
        options.shortcut_column_width,
        0,
        text_ctx,
    ) {
        None => total_avail,
        Some(slot) => (total_avail - slot.slot_width - TREE_SHORTCUT_GAP).max(0.0),
    }
}

#[must_use]
pub fn emit_tree_row(
    desc: &TreeViewDesc,
    row: &TreeViewRow,
    selected: bool,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: TreeViewTokens,
) -> WidgetOutput {
    emit_tree_row_with_icon(
        desc,
        row,
        TreeRowIcon::None,
        selected,
        control,
        label,
        tokens,
    )
}

#[must_use]
pub fn emit_tree_row_with_icon(
    desc: &TreeViewDesc,
    row: &TreeViewRow,
    icon: TreeRowIcon,
    selected: bool,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: TreeViewTokens,
) -> WidgetOutput {
    emit_tree_row_with_options(
        desc,
        row,
        icon,
        TreeRowOptions::default(),
        selected,
        control,
        label,
        tokens,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_tree_row_with_options(
    desc: &TreeViewDesc,
    row: &TreeViewRow,
    icon: TreeRowIcon,
    options: TreeRowOptions,
    selected: bool,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: TreeViewTokens,
) -> WidgetOutput {
    emit_tree_row_with_options_inner(
        desc,
        row,
        icon,
        options,
        selected,
        control,
        label,
        tokens,
        None,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_tree_row_with_options_and_text_ctx(
    desc: &TreeViewDesc,
    row: &TreeViewRow,
    icon: TreeRowIcon,
    options: TreeRowOptions,
    selected: bool,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: TreeViewTokens,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    emit_tree_row_with_options_inner(
        desc,
        row,
        icon,
        options,
        selected,
        control,
        label,
        tokens,
        text_ctx,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_tree_row_with_options_and_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    desc: &TreeViewDesc,
    row: &TreeViewRow,
    icon: TreeRowIcon,
    options: TreeRowOptions,
    selected: bool,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: TreeViewTokens,
    mut shape: F,
) -> WidgetOutput {
    emit_tree_row_with_options_inner(
        desc,
        row,
        icon,
        options,
        selected,
        control,
        label,
        tokens,
        None,
        Some(&mut shape),
    )
}

#[expect(clippy::too_many_arguments)]
fn emit_tree_row_with_options_inner<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    desc: &TreeViewDesc,
    row: &TreeViewRow,
    icon: TreeRowIcon,
    options: TreeRowOptions,
    selected: bool,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: TreeViewTokens,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    shaper: Option<&mut F>,
) -> WidgetOutput {
    let disabled = control.disabled;
    let rect = row.rect;
    let scroll_x = if desc.horizontal_scroll && options.scroll_x.is_finite() {
        options.scroll_x.max(0.0)
    } else {
        0.0
    };
    let guide_range = visible_indent_guide_range(desc, rect, row.row.depth, scroll_x);
    let visible_guide_cap = guide_range.len().min(TREE_MAX_VISIBLE_INDENT_GUIDES);
    let mut primitives = Vec::with_capacity(12 + label.len() + visible_guide_cap);
    let mut payloads = Vec::with_capacity(label.len() + 4);

    let context_target = !disabled && options.context_target;
    let drop_target = !disabled && (options.drop_target || desc.drop_target == Some(row.row.id));
    let fill = if !disabled && control.phase == PointerPhase::Pressed {
        Token::PRESSED
    } else if selected {
        tokens.row_selected
    } else if (!disabled && control.phase == PointerPhase::Hovered) || context_target {
        tokens.row_hover
    } else {
        tokens.row
    };
    let (outline_token, outline_width, outline_role, outline_opacity) = if drop_target {
        (
            tokens.drop_target_border,
            2.0,
            crate::OutlineWidthRole::Primary,
            1.0,
        )
    } else if !disabled {
        if let Some(highlight) = options.border_highlight {
            (highlight, 1.5, crate::OutlineWidthRole::LightFocus, 1.0)
        } else if context_target {
            (
                tokens.focus_ring,
                1.5,
                crate::OutlineWidthRole::LightFocus,
                1.0,
            )
        } else {
            (Token::NONE, 1.5, crate::OutlineWidthRole::LightFocus, 0.0)
        }
    } else {
        (Token::NONE, 1.5, crate::OutlineWidthRole::LightFocus, 0.0)
    };
    let row_z = desc.z.saturating_add(1);
    let row_opacity = options.opacity.clamp(0.0, 1.0);

    let background = Rect::new(
        rect.origin.x + 4.0,
        rect.origin.y + 2.0,
        (rect.size.x - 8.0).max(0.0),
        (rect.size.y - 4.0).max(0.0),
    );
    let mut bg_inst = surface(
        background,
        4.0,
        fill,
        row_z,
    );
    bg_inst.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, row_opacity);
    primitives.push(bg_inst);
    if drop_target {
        let mut tint = surface(background, 4.0, tokens.drop_target_fill, row_z);
        tint.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, 0.14 * row_opacity);
        primitives.push(tint);
    } else if let Some(tint_token) = options.tint_fill {
        let mut tint = surface(background, 4.0, tint_token, row_z);
        tint.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, 0.10 * row_opacity);
        primitives.push(tint);
    }

    if desc.selection_indicator {
        let pill_h = (rect.size.y - 12.0).clamp(12.0, 16.0);
        let indicator = Rect::new(
            rect.origin.x + 4.0,
            rect.origin.y + (rect.size.y - pill_h) * 0.5,
            3.0,
            pill_h,
        );
        let mut indicator_inst = instance(
            indicator,
            [1.5; 4],
            Token::PRIMARY,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Border,
            row_z,
        );
        let indicator_alpha = if selected { row_opacity } else { 0.0 };
        indicator_inst.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(indicator_inst.depth_u16(), indicator_alpha);
        primitives.push(indicator_inst);
    }

    let outline_idx = primitives.len();
    primitives.push(outset_outline(
        background,
        4.0,
        outline_token,
        outline_width,
        0.0,
        outline_opacity * row_opacity,
        row_z,
    ));
    let outset_outlines = vec![crate::OutsetOutlineSpec::uniform(
        outline_idx,
        background,
        4.0,
        outline_role,
    )];

    let indent = desc.indent;
    if desc.indent_guides {
        for level in guide_range {
            let level_start = desc.indent_policy.indent_px(level, indent);
            let level_end = desc.indent_policy.indent_px(level.saturating_add(1), indent);
            let x = rect.origin.x + (level_start + level_end) * 0.5 - scroll_x;
            if x < rect.origin.x || x > rect.max().x {
                continue;
            }
            let guide = Rect::new(x, rect.origin.y, 1.0, rect.size.y);
            let mut guide_inst = instance(
                guide,
                [0.0; 4],
                tokens.guide,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Line,
                SubElement::Content,
                row_z,
            );
            guide_inst.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, row_opacity);
            primitives.push(guide_inst);
        }
    }

    let show_chevron = row.row.has_children && !options.hide_expand_chevron;
    let arrow_x = rect.origin.x + desc.indent_for_depth(row.row.depth) + 14.0 - scroll_x;
    let centre = [arrow_x + 6.0, rect.origin.y + rect.size.y * 0.5];
    if show_chevron {
        let arrow_color = if disabled || row.row.is_loading {
            Token::TEXT_DISABLED
        } else {
            tokens.arrow
        };
        let angle_deg = options.chevron_angle_deg.unwrap_or(if row.row.expanded {
            TREE_CHEVRON_EXPANDED_ANGLE_DEG
        } else {
            TREE_CHEVRON_COLLAPSED_ANGLE_DEG
        });
        let (a, b, c) = tree_chevron_points(centre, angle_deg);
        let chevron_start = primitives.len();
        curve_stroke(
            a,
            b,
            1.5,
            arrow_color,
            row_z,
            &mut primitives,
            &mut payloads,
        );
        curve_stroke(
            b,
            c,
            1.5,
            arrow_color,
            row_z,
            &mut primitives,
            &mut payloads,
        );
        for prim in &mut primitives[chevron_start..] {
            prim.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), row_opacity);
        }
    }

    let mut shaper = shaper;
    if let (Some(badge_rect), Some(badge_text)) = (
        tree_row_depth_badge_rect(desc, rect, row.row.depth, scroll_x),
        desc.indent_policy.depth_badge_text(row.row.depth),
    ) && (!desc.horizontal_scroll
        || (badge_rect.max().x >= rect.origin.x && badge_rect.origin.x <= rect.max().x))
    {
        let badge_font_size =
            TREE_FONT_SIZE_DENSE.min(unbound_theme::typography::font_size::MICRO);
        let mut pill = surface(badge_rect, badge_rect.size.y * 0.5, Token::HOVER, row_z);
        pill.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, row_opacity);
        primitives.push(pill);
        let pad_x = 4.0f32;
        let badge_quads = if let Some(shape_fn) = shaper.as_deref_mut() {
            shape_fn(
                &badge_text,
                Vec2::new(
                    badge_rect.origin.x + pad_x,
                    badge_rect.origin.y + (badge_rect.size.y - badge_font_size) * 0.5,
                ),
                badge_font_size,
            )
        } else if let Some(ctx) = text_ctx.as_deref_mut() {
            ctx.shape_line(
                &badge_text,
                badge_rect,
                badge_font_size,
                unbound_theme::typography::weight::REGULAR,
                AlignX::Center,
                AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        if !badge_quads.is_empty() {
            glyphs_with_opacity(
                &badge_quads,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                row_opacity,
                row_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let icon_rect = Rect::new(
        arrow_x + 16.0 + desc.indent_policy.depth_badge_reserve(row.row.depth),
        rect.origin.y + (rect.size.y - TREE_ICON_SIZE) * 0.5,
        TREE_ICON_SIZE,
        TREE_ICON_SIZE,
    );
    let icon_color = if disabled {
        Token::TEXT_DISABLED
    } else if selected {
        tokens.text_selected
    } else {
        tokens.text
    };
    let mut icons = Vec::new();
    let has_icon = icon != TreeRowIcon::None;
    push_widget_icon_command_with_opacity(
        &icon,
        icon_rect,
        TREE_ICON_SIZE,
        icon_color,
        row_opacity,
        disabled,
        row_z,
        &mut icons,
    );
    if has_icon {
        push_icon_badge_command(
            options.icon_badge,
            icon_rect,
            icon_color,
            disabled,
            row_z,
            &mut icons,
        );
    }

    if let Some(trailing_icon) = options.trailing_icon {
        let trailing_rect = tree_row_trailing_icon_rect(rect);
        let trailing_color = if disabled {
            Token::TEXT_DISABLED
        } else {
            options.trailing_icon_color.unwrap_or(tokens.arrow)
        };
        icons.push(
            IconDrawCommand::centered(
                IconSource::fluent(trailing_icon),
                trailing_rect,
                TREE_TRAILING_ICON_SIZE,
                IconRenderOptions::new(trailing_color)
                    .with_opacity(row_opacity)
                    .with_disabled(disabled)
                    .with_z(row_z),
            )
            .with_motion_slot(icon_motion_m1_dense(
                1,
                None,
                disabled,
                false,
            )),
        );
    }

    let mut shortcut_right_used = 0.0f32;
    let mut shortcut_a11y = String::new();
    if let Some(spec) = options.shortcut.as_ref().filter(|s| !s.is_empty()) {
        let has_trailing = options.trailing_icon.is_some();
        let avail_w =
            tree_row_shortcut_available_width(desc, row.row.depth, has_icon, has_trailing);
        if let Some(slot) = crate::menu::resolve_trailing_shortcut_slot(
            spec,
            desc.shortcut_dialect,
            KbdSize::Xs,
            avail_w,
            options.shortcut_column_width,
            row_z,
            text_ctx.as_deref_mut(),
        ) {
            let hint_h = KbdSize::Xs.height();
            let hint_y = rect.origin.y + (rect.size.y - hint_h) * 0.5;
            let right_edge = rect.max().x
                - if has_trailing {
                    TREE_TRAILING_ICON_INSET + TREE_TRAILING_ICON_SIZE + TREE_ICON_GAP
                } else {
                    TREE_TRAILING_ICON_INSET
                };
            let label_x = tree_row_label_x(desc, row.row.depth, has_icon);
            let slot_w = slot.slot_width;
            let hint_x = (right_edge - slot_w).max(label_x);
            let mut hint_desc = slot.hint_desc;
            hint_desc.rect = Rect::new(hint_x, hint_y, slot.hint_width, hint_h);
            let hint_state = ControlState {
                disabled,
                ..ControlState::default()
            };
            let hint_node = row.row.id ^ 0x5452_4545_0002;
            shortcut_right_used = slot_w + TREE_SHORTCUT_GAP;
            let mut hint_out = if let Some(shape_fn) = shaper.as_deref_mut() {
                emit_shortcut_hint_with_shaper(hint_node, &hint_desc, hint_state, shape_fn)
            } else {
                emit_shortcut_hint(hint_node, &hint_desc, hint_state, text_ctx.as_deref_mut())
            };
            if row_opacity < 1.0 {
                for prim in &mut hint_out.primitives {
                    let next_alpha = prim.opacity() * row_opacity;
                    prim.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), next_alpha);
                }
            }
            WidgetOutput::extend_primitives_and_payloads(
                &mut primitives,
                &mut payloads,
                hint_out.primitives,
                hint_out.payloads,
            );
            shortcut_a11y = spec.a11y_label(slot.dialect);
        }
    }

    let row_font_size = desc.font_size();
    let label_x = tree_row_label_x_with_scroll(desc, row.row.depth, has_icon, scroll_x);
    let use_label_spans =
        !options.label_spans.is_empty() && (shaper.is_some() || text_ctx.is_some());
    if use_label_spans {
        let mut cursor_x = label_x;
        let baseline_y = rect.origin.y + (rect.size.y - row_font_size) * 0.5;
        for span in &options.label_spans {
            if span.text.is_empty() {
                continue;
            }
            let (quads, advance) = if let Some(shape_fn) = shaper.as_deref_mut() {
                let q = shape_fn(&span.text, Vec2::new(cursor_x, baseline_y), row_font_size);
                let adv = q
                    .iter()
                    .map(|g| g.rect.max().x - cursor_x)
                    .fold(0.0f32, f32::max)
                    .max(span.text.chars().count() as f32 * row_font_size * 0.55);
                (q, adv)
            } else if let Some(ctx) = text_ctx.as_deref_mut() {
                let measured = ctx.measure_line(
                    &span.text,
                    row_font_size,
                    unbound_theme::typography::weight::REGULAR,
                );
                let span_rect = Rect::new(cursor_x, rect.origin.y, measured.x.max(1.0), rect.size.y);
                let q = ctx.shape_line(
                    &span.text,
                    span_rect,
                    row_font_size,
                    unbound_theme::typography::weight::REGULAR,
                    AlignX::Left,
                    AlignY::Middle,
                );
                (q, measured.x)
            } else {
                (Vec::new(), 0.0)
            };
            let span_color = if disabled {
                Token::TEXT_DISABLED
            } else {
                span.color
            };
            glyphs_with_opacity(
                &quads,
                span_color,
                row_opacity,
                row_z,
                &mut primitives,
                &mut payloads,
            );
            cursor_x += advance;
        }
    } else {
        glyphs_with_opacity(
            label,
            if disabled {
                Token::TEXT_DISABLED
            } else if selected {
                tokens.text_selected
            } else {
                tokens.text
            },
            row_opacity,
            row_z,
            &mut primitives,
            &mut payloads,
        );
    }

    let has_trailing_extras = options.trailing_badge.is_some()
        || !options.status_dots.is_empty()
        || options.secondary_text.is_some();
    if has_trailing_extras {
        let mut right_cursor = rect.max().x
            - if options.trailing_icon.is_some() {
                TREE_TRAILING_ICON_INSET + TREE_TRAILING_ICON_SIZE + TREE_ICON_GAP
            } else {
                TREE_TRAILING_ICON_INSET
            }
            - shortcut_right_used;
        let badge_font_size = TREE_FONT_SIZE_DENSE.min(unbound_theme::typography::font_size::MICRO);

        if let Some(badge) = options.trailing_badge.as_ref()
            && !badge.text.is_empty()
        {
            let text_w = if let Some(ctx) = text_ctx.as_deref_mut() {
                ctx.measure_line(
                    &badge.text,
                    badge_font_size,
                    unbound_theme::typography::weight::REGULAR,
                )
                .x
            } else {
                badge.text.chars().count() as f32 * badge_font_size * 0.62
            };
            let pad_x = 6.0f32;
            let badge_w = (text_w + pad_x * 2.0).max(16.0);
            let badge_h = (rect.size.y - 8.0).clamp(14.0, 18.0);
            let badge_x = (right_cursor - badge_w).max(rect.origin.x);
            let badge_y = rect.origin.y + (rect.size.y - badge_h) * 0.5;
            let badge_rect = Rect::new(badge_x, badge_y, badge_w, badge_h);
            let mut pill = surface(badge_rect, badge_h * 0.5, badge.background, row_z);
            pill.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, row_opacity);
            primitives.push(pill);

            let badge_quads = if let Some(shape_fn) = shaper.as_deref_mut() {
                shape_fn(
                    &badge.text,
                    Vec2::new(badge_x + pad_x, badge_y + (badge_h - badge_font_size) * 0.5),
                    badge_font_size,
                )
            } else if let Some(ctx) = text_ctx.as_deref_mut() {
                ctx.shape_line(
                    &badge.text,
                    badge_rect,
                    badge_font_size,
                    unbound_theme::typography::weight::REGULAR,
                    AlignX::Center,
                    AlignY::Middle,
                )
            } else {
                Vec::new()
            };
            if !badge_quads.is_empty() {
                glyphs_with_opacity(
                    &badge_quads,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        badge.text_color
                    },
                    row_opacity,
                    row_z,
                    &mut primitives,
                    &mut payloads,
                );
            }
            right_cursor = badge_x - 6.0;
        }

        if !options.status_dots.is_empty() {
            let dot_size = 6.0f32;
            let dot_gap = 4.0f32;
            let dot_y = rect.origin.y + (rect.size.y - dot_size) * 0.5;
            for dot in options.status_dots.iter().rev() {
                let dot_x = (right_cursor - dot_size).max(rect.origin.x);
                let dot_rect = Rect::new(dot_x, dot_y, dot_size, dot_size);
                let dot_color = if disabled {
                    Token::TEXT_DISABLED
                } else {
                    dot.color
                };
                let mut dot_inst = instance(
                    dot_rect,
                    [dot_size * 0.5; 4],
                    dot_color,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Content,
                    row_z,
                );
                dot_inst.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(row_z, row_opacity);
                primitives.push(dot_inst);
                right_cursor = dot_x - dot_gap;
            }
            right_cursor -= 2.0;
        }

        if let Some((sec_text, sec_color)) = options.secondary_text.as_ref()
            && !sec_text.is_empty()
        {
            let sec_font_size = TREE_FONT_SIZE_DENSE;
            let sec_w = if let Some(ctx) = text_ctx.as_deref_mut() {
                ctx.measure_line(
                    sec_text,
                    sec_font_size,
                    unbound_theme::typography::weight::REGULAR,
                )
                .x
            } else {
                sec_text.chars().count() as f32 * sec_font_size * 0.58
            };
            let sec_x = (right_cursor - sec_w).max(rect.origin.x);
            let sec_rect = Rect::new(sec_x, rect.origin.y, sec_w.max(1.0), rect.size.y);
            let sec_quads = if let Some(shape_fn) = shaper {
                shape_fn(
                    sec_text,
                    Vec2::new(sec_x, rect.origin.y + (rect.size.y - sec_font_size) * 0.5),
                    sec_font_size,
                )
            } else if let Some(ctx) = text_ctx {
                ctx.shape_line(
                    sec_text,
                    sec_rect,
                    sec_font_size,
                    unbound_theme::typography::weight::REGULAR,
                    AlignX::Right,
                    AlignY::Middle,
                )
            } else {
                Vec::new()
            };
            if !sec_quads.is_empty() {
                glyphs_with_opacity(
                    &sec_quads,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        sec_color.unwrap_or(Token::TEXT_SECONDARY)
                    },
                    row_opacity,
                    row_z,
                    &mut primitives,
                    &mut payloads,
                );
            }
        }
    }
    let focus_visual =
        (control.focus_visible && !disabled).then(|| crate::FocusVisualSpec::standard(rect, 4.0));

    let hit = (!disabled).then(|| {
        HitRegion::new(row.row.id, CONTROL_LAYER, u32::from(row_z), rect)
            .with_shape(Shape::Rounded {
                radii: [4.0; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let row_label = options
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            if options.label_spans.is_empty() {
                None
            } else {
                let joined: String = options
                    .label_spans
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect();
                let trimmed = joined.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            }
        })
        .unwrap_or_else(|| format!("Tree item {}", row.item + 1));
    let mut a11y = A11yNode::new(Role::TreeItem, row_label, rect)
        .clickable()
        .disabled(disabled)
        .with_pos_in_set(row.item + 1);
    if !shortcut_a11y.is_empty() {
        a11y.description = shortcut_a11y;
    }
    a11y.selected = selected;
    a11y.level = u32::from(row.row.depth) + 1;
    if show_chevron {
        a11y.expanded = Some(row.row.expanded);
        if !disabled {
            a11y.actions.insert(if row.row.expanded {
                A11yAction::Collapse
            } else {
                A11yAction::Expand
            });
        }
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: false,
        focus_visual,
        outset_outlines,
        ..Default::default()
    };
    if show_chevron && !disabled {
        let toggle_key = tree_toggle_node(row.row.id);
        let toggle_h = 20.0f32.min(rect.size.y);
        let toggle_r = Rect::new(
            arrow_x - 4.0,
            rect.origin.y + (rect.size.y - toggle_h) * 0.5,
            20.0,
            toggle_h,
        );
        out.with_sub_control(
            toggle_key,
            HitRegion::new(
                toggle_key,
                CONTROL_LAYER,
                u32::from(row_z).saturating_add(1),
                toggle_r,
            )
            .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, "Toggle branch", toggle_r).clickable(),
            false,
        );
    }
    if !options.trailing_actions.is_empty() {
        let action_btn_w = 22.0f32;
        let action_btn_h = 22.0f32.min(rect.size.y);
        let action_gap = 2.0f32;
        let mut action_right = rect.max().x
            - if options.trailing_icon.is_some() {
                TREE_TRAILING_ICON_INSET + TREE_TRAILING_ICON_SIZE + TREE_ICON_GAP
            } else {
                TREE_TRAILING_ICON_INSET
            };
        let action_y = rect.origin.y + (rect.size.y - action_btn_h) * 0.5;
        for (action_idx, action) in options.trailing_actions.iter().enumerate().rev() {
            let btn_x = (action_right - action_btn_w).max(rect.origin.x);
            let btn_rect = Rect::new(btn_x, action_y, action_btn_w, action_btn_h);
            let icon_color = if disabled {
                Token::TEXT_DISABLED
            } else if let Some(custom) = action.color {
                custom
            } else if action.active {
                Token::PRIMARY
            } else {
                tokens.arrow
            };
            out.icons.push(IconDrawCommand::centered(
                IconSource::fluent(action.icon),
                btn_rect,
                TREE_TRAILING_ICON_SIZE,
                IconRenderOptions::new(icon_color)
                    .with_opacity(row_opacity)
                    .with_disabled(disabled)
                    .with_z(row_z.saturating_add(1)),
            ));
            if !disabled {
                let action_key = tree_trailing_action_node(row.row.id, action_idx);
                let label = if action.tooltip.trim().is_empty() {
                    format!("Action {}", action.action_id)
                } else {
                    action.tooltip.clone()
                };
                out.with_sub_control(
                    action_key,
                    HitRegion::new(
                        action_key,
                        CONTROL_LAYER,
                        u32::from(row_z).saturating_add(1),
                        btn_rect,
                    )
                    .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::Button, label, btn_rect).clickable(),
                    false,
                );
            }
            action_right = btn_x - action_gap;
        }
    }
    if let Some(clip_rect) = options.clip_rect {
        let clip_idx = out.push_clip(GpuClipNode::from_aabb(clip_rect.to_min_max_array()));
        for prim in &mut out.primitives {
            prim.clip_idx = clip_idx;
        }
        for icon_cmd in &mut out.icons {
            icon_cmd.clip_idx = clip_idx;
        }
    }
    out
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_tree_skeleton_row(
    desc: &TreeViewDesc,
    row_rect: Rect,
    depth: u16,
    width_ratio: f32,
    opacity: f32,
    shimmer_phase: Option<f32>,
    skeleton_state: &SkeletonState,
    policy: MotionPolicy,
) -> WidgetOutput {
    let row_z = desc.z.saturating_add(1);
    let alpha = opacity.clamp(0.0, 1.0);
    let arrow_x = row_rect.origin.x + desc.indent_for_depth(depth) + 14.0;
    let icon_rect = Rect::new(
        arrow_x + 16.0 + desc.indent_policy.depth_badge_reserve(depth),
        row_rect.origin.y + (row_rect.size.y - TREE_ICON_SIZE) * 0.5,
        TREE_ICON_SIZE,
        TREE_ICON_SIZE,
    );
    let label_x = tree_row_label_x(desc, depth, true);
    let max_label_w = tree_row_label_max_width(desc, depth, true, false);
    let ratio = if width_ratio.is_finite() {
        width_ratio.clamp(0.1, 1.0)
    } else {
        0.54
    };
    let label_w = (max_label_w * ratio).max(0.0);
    let label_h = (row_rect.size.y * 0.42).clamp(10.0, 14.0);
    let label_rect = Rect::new(
        label_x,
        row_rect.origin.y + (row_rect.size.y - label_h) * 0.5,
        label_w,
        label_h,
    );

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::with_capacity(2);

    if icon_rect.size.x > 0.0 && icon_rect.size.y > 0.0 {
        let icon_out = SkeletonDesc::new(icon_rect)
            .animated()
            .with_shared_phase(shimmer_phase)
            .with_radius(4.0)
            .with_z(row_z)
            .render_with_policy(skeleton_state, policy);
        WidgetOutput::extend_primitives_and_payloads(
            &mut primitives,
            &mut payloads,
            icon_out.primitives,
            icon_out.payloads,
        );
    }
    if label_rect.size.x > 0.0 && label_rect.size.y > 0.0 {
        let label_out = SkeletonDesc::new(label_rect)
            .animated()
            .with_shared_phase(shimmer_phase)
            .with_radius(4.0)
            .with_z(row_z)
            .render_with_policy(skeleton_state, policy);
        WidgetOutput::extend_primitives_and_payloads(
            &mut primitives,
            &mut payloads,
            label_out.primitives,
            label_out.payloads,
        );
    }

    if alpha < 1.0 {
        for prim in &mut primitives {
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), alpha);
        }
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

#[must_use]
pub fn tree_chevron_points(centre: [f32; 2], angle_deg: f32) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let arm = 4.0;
    let clamped = if angle_deg.is_finite() {
        angle_deg.clamp(
            TREE_CHEVRON_COLLAPSED_ANGLE_DEG,
            TREE_CHEVRON_EXPANDED_ANGLE_DEG,
        )
    } else {
        TREE_CHEVRON_COLLAPSED_ANGLE_DEG
    };
    if clamped <= TREE_CHEVRON_COLLAPSED_ANGLE_DEG {
        return (
            [centre[0] - arm * 0.5, centre[1] - arm],
            [centre[0] + arm * 0.5, centre[1]],
            [centre[0] - arm * 0.5, centre[1] + arm],
        );
    }
    if clamped >= TREE_CHEVRON_EXPANDED_ANGLE_DEG {
        return (
            [centre[0] + arm, centre[1] - arm * 0.5],
            [centre[0], centre[1] + arm * 0.5],
            [centre[0] - arm, centre[1] - arm * 0.5],
        );
    }
    let (sin, cos) = clamped.to_radians().sin_cos();
    let rotate = |dx: f32, dy: f32| -> [f32; 2] {
        [
            centre[0] + dx * cos - dy * sin,
            centre[1] + dx * sin + dy * cos,
        ]
    };
    (
        rotate(-arm * 0.5, -arm),
        rotate(arm * 0.5, 0.0),
        rotate(-arm * 0.5, arm),
    )
}

#[must_use]
pub const fn tree_toggle_node(row_id: u64) -> u64 {
    row_id ^ 0x5452_4545_0001
}

#[must_use]
pub const fn tree_trailing_action_node(row_id: u64, action_index: usize) -> u64 {
    row_id ^ 0x5452_4143_0000_u64 ^ ((action_index as u64).wrapping_add(1) << 8)
}

#[must_use]
pub fn resolve_tree_trailing_action_hit(
    hit_node: u64,
    row_ids: &[u64],
    max_actions: usize,
) -> Option<(u64, usize)> {
    for action_idx in 0..max_actions {
        let candidate_row = tree_trailing_action_node(hit_node, action_idx);
        if row_ids.contains(&candidate_row) {
            return Some((candidate_row, action_idx));
        }
    }
    None
}

#[must_use]
pub fn resolve_tree_row_hit(hit_node: u64, row_ids: &[u64]) -> Option<u64> {
    if row_ids.contains(&hit_node) {
        return Some(hit_node);
    }
    let candidate = tree_toggle_node(hit_node);
    if row_ids.contains(&candidate) {
        return Some(candidate);
    }
    None
}

#[must_use]
pub fn emit_tree_row_divider(
    desc: &TreeViewDesc,
    row: &TreeViewRow,
    tokens: TreeViewTokens,
) -> WidgetOutput {
    let inset = 12.0;
    let width = (row.rect.size.x - inset * 2.0).max(0.0);
    let primitives = if width > 0.0 {
        let line_y = row.rect.origin.y - TREE_DIVIDER_HEIGHT * 0.5;
        let line_rect = Rect::new(row.rect.origin.x + inset, line_y, width, 1.0);
        vec![instance(
            line_rect,
            [0.0; 4],
            tokens.guide,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Content,
            desc.z.saturating_add(1),
        )]
    } else {
        Vec::new()
    };
    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_tree_background(desc: &TreeViewDesc, tokens: TreeViewTokens) -> WidgetOutput {
    WidgetOutput {
        primitives: vec![outlined(
            desc.rect,
            0.0,
            tokens.background,
            Token::NONE,
            0.0,
            0.0,
            desc.z,
        )],
        payloads: Vec::new(),
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_tree_background_with_hit(
    node: u64,
    desc: &TreeViewDesc,
    tokens: TreeViewTokens,
) -> WidgetOutput {
    let mut out = emit_tree_background(desc, tokens);
    out.hit = Some(HitRegion::new(
        node,
        CONTROL_LAYER,
        u32::from(desc.z),
        desc.rect,
    ));
    out.a11y = Some(A11yNode::new(Role::Tree, "Tree view", desc.rect).with_focusable(true));
    out.focusable = true;
    let scope = unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST);
    out.with_focus_scope(scope, |o| {
        o.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Custom)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TREE_VIEW),
        );
    });
    out
}

#[must_use]
pub fn emit_tree_background_with_state(
    node: u64,
    desc: &TreeViewDesc,
    state: &TreeViewState,
    tokens: TreeViewTokens,
    disabled: bool,
) -> WidgetOutput {
    let mut out = emit_tree_background_with_hit(node, desc, tokens);
    let mut tree_a11y = A11yNode::new(Role::Tree, "Tree view", desc.rect)
        .disabled(disabled)
        .with_focusable(!disabled)
        .with_size_of_set(state.tree.row_count());
    if let Some(active) = state
        .focused
        .or_else(|| state.selected.iter().next().copied())
    {
        tree_a11y = tree_a11y.with_active_descendant(active);
    }
    out.a11y = Some(tree_a11y);
    out.focusable = !disabled;
    let text_input_mode = if !disabled && state.rename_editor().is_some() {
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [
                desc.rect.origin.x,
                desc.rect.origin.y,
                desc.rect.size.x,
                desc.rect.size.y,
            ],
        )
    } else {
        unbound_input::TextInputMode::None
    };
    out.focus_emits.clear();
    if !disabled {
        let scope = unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
            .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST);
        out.with_focus_scope(scope, |o| {
            o.push_focus_node(
                unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                    .with_activation(unbound_input::ActivationPolicy::Custom)
                    .with_text_input(text_input_mode)
                    .with_shortcut_context(unbound_input::commands::builtin_contexts::TREE_VIEW),
            );
        });
    }
    if !disabled
        && desc.allow_reorder
        && state.is_reordering()
        && let Some(line_rect) = state.reorder_insertion_line_rect(desc)
    {
        out.primitives.push(surface(
            line_rect,
            0.0,
            Token::PRIMARY,
            desc.z.saturating_add(4),
        ));
    }
    out.text_input_mode = text_input_mode;
    out
}

#[must_use]
pub fn emit_tree_scrollbar(
    node: u64,
    desc: &TreeViewDesc,
    state: &TreeViewState,
    control: ControlState,
) -> ScrollBarOutput {
    let mut bar = state.scrollbar_desc(desc);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let mut out = emit_scrollbar(node, &bar);
    out.output
        .scroll_areas
        .push(crate::scroll::ScrollableArea::from_scrollbar_desc(
            node,
            &bar,
            crate::scroll::ScrollPersistence::Ephemeral,
        ));
    out
}

#[must_use]
pub fn emit_tree_horizontal_scrollbar(
    node: u64,
    desc: &TreeViewDesc,
    state: &TreeViewState,
    control: ControlState,
) -> ScrollBarOutput {
    if !desc.horizontal_scroll {
        return ScrollBarOutput::default();
    }
    let mut bar = state.horizontal_scrollbar_desc(desc);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let mut out = emit_scrollbar(node, &bar);
    out.output
        .scroll_areas
        .push(crate::scroll::ScrollableArea::from_scrollbar_desc(
            node,
            &bar,
            crate::scroll::ScrollPersistence::Ephemeral,
        ));
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreeViewContextAction {
    ExpandNode,
    CollapseNode,
    ExpandSiblings,
    CollapseSiblings,
    ExpandSubtree,
    CollapseSubtree,
    ExpandAll,
    CollapseAll,
    ExpandToDepth(u16),
}

impl TreeViewContextAction {
    #[must_use]
    pub fn menu_id(self) -> String {
        match self {
            Self::ExpandNode => "tree.expand_node".to_owned(),
            Self::CollapseNode => "tree.collapse_node".to_owned(),
            Self::ExpandSiblings => "tree.expand_siblings".to_owned(),
            Self::CollapseSiblings => "tree.collapse_siblings".to_owned(),
            Self::ExpandSubtree => "tree.expand_subtree".to_owned(),
            Self::CollapseSubtree => "tree.collapse_subtree".to_owned(),
            Self::ExpandAll => "tree.expand_all".to_owned(),
            Self::CollapseAll => "tree.collapse_all".to_owned(),
            Self::ExpandToDepth(depth) => format!("tree.expand_to_depth.{depth}"),
        }
    }

    #[must_use]
    pub fn from_menu_id(id: &str) -> Option<Self> {
        match id {
            "tree.expand_node" => Some(Self::ExpandNode),
            "tree.collapse_node" => Some(Self::CollapseNode),
            "tree.expand_siblings" => Some(Self::ExpandSiblings),
            "tree.collapse_siblings" => Some(Self::CollapseSiblings),
            "tree.expand_subtree" => Some(Self::ExpandSubtree),
            "tree.collapse_subtree" => Some(Self::CollapseSubtree),
            "tree.expand_all" => Some(Self::ExpandAll),
            "tree.collapse_all" => Some(Self::CollapseAll),
            _ => id
                .strip_prefix("tree.expand_to_depth.")
                .and_then(|s| s.parse::<u16>().ok())
                .map(Self::ExpandToDepth),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeContextMenuContext {
    pub has_children: bool,
    pub is_expanded: bool,
    pub has_expandable_siblings: bool,
    pub max_depth: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreeContextMenuLabel {
    ExpandNode,
    CollapseNode,
    ExpandSiblings,
    CollapseSiblings,
    ExpandSubtree,
    CollapseSubtree,
    ExpandAll,
    CollapseAll,
    ExpandToDepthSubmenu,
    DepthLevel {
        depth: u16,
        is_deepest_overflow: bool,
    },
}

#[must_use]
pub fn default_tree_context_menu_label(label: TreeContextMenuLabel) -> String {
    match label {
        TreeContextMenuLabel::ExpandNode => "Expand".to_owned(),
        TreeContextMenuLabel::CollapseNode => "Collapse".to_owned(),
        TreeContextMenuLabel::ExpandSiblings => "Expand Siblings".to_owned(),
        TreeContextMenuLabel::CollapseSiblings => "Collapse Siblings".to_owned(),
        TreeContextMenuLabel::ExpandSubtree => "Expand Subtree".to_owned(),
        TreeContextMenuLabel::CollapseSubtree => "Collapse Subtree".to_owned(),
        TreeContextMenuLabel::ExpandAll => "Expand All".to_owned(),
        TreeContextMenuLabel::CollapseAll => "Collapse All".to_owned(),
        TreeContextMenuLabel::ExpandToDepthSubmenu => "Expand to Depth".to_owned(),
        TreeContextMenuLabel::DepthLevel {
            depth,
            is_deepest_overflow,
        } => {
            if is_deepest_overflow {
                format!("Depth {depth} (Deepest)")
            } else {
                format!("Depth {depth}")
            }
        }
    }
}

#[must_use]
pub fn build_tree_context_menu_items<F>(
    ctx: TreeContextMenuContext,
    mut label_of: F,
) -> Vec<MenuItem>
where
    F: FnMut(TreeContextMenuLabel) -> String,
{
    let mut items = Vec::new();
    let mut has_node_section = false;

    if ctx.has_children {
        let (action, key) = if ctx.is_expanded {
            (
                TreeViewContextAction::CollapseNode,
                TreeContextMenuLabel::CollapseNode,
            )
        } else {
            (
                TreeViewContextAction::ExpandNode,
                TreeContextMenuLabel::ExpandNode,
            )
        };
        items.push(MenuItem::action(label_of(key)).with_id(action.menu_id()));
        has_node_section = true;
    }

    if ctx.has_expandable_siblings {
        items.push(
            MenuItem::action(label_of(TreeContextMenuLabel::ExpandSiblings))
                .with_id(TreeViewContextAction::ExpandSiblings.menu_id()),
        );
        items.push(
            MenuItem::action(label_of(TreeContextMenuLabel::CollapseSiblings))
                .with_id(TreeViewContextAction::CollapseSiblings.menu_id()),
        );
        has_node_section = true;
    }

    if ctx.has_children {
        items.push(
            MenuItem::action(label_of(TreeContextMenuLabel::ExpandSubtree))
                .with_id(TreeViewContextAction::ExpandSubtree.menu_id()),
        );
        items.push(
            MenuItem::action(label_of(TreeContextMenuLabel::CollapseSubtree))
                .with_id(TreeViewContextAction::CollapseSubtree.menu_id()),
        );
        has_node_section = true;
    }

    if has_node_section {
        items.push(MenuItem::separator());
    }

    items.push(
        MenuItem::action(label_of(TreeContextMenuLabel::ExpandAll))
            .with_id(TreeViewContextAction::ExpandAll.menu_id()),
    );
    items.push(
        MenuItem::action(label_of(TreeContextMenuLabel::CollapseAll))
            .with_id(TreeViewContextAction::CollapseAll.menu_id()),
    );

    if ctx.max_depth >= 1 {
        let inline_max = ctx.max_depth.min(TREE_CONTEXT_MENU_MAX_INLINE_DEPTH);
        let mut depth_items = Vec::with_capacity(usize::from(inline_max) + 2);
        for d in 1..=inline_max {
            depth_items.push(
                MenuItem::action(label_of(TreeContextMenuLabel::DepthLevel {
                    depth: d,
                    is_deepest_overflow: false,
                }))
                .with_id(TreeViewContextAction::ExpandToDepth(d).menu_id()),
            );
        }
        if ctx.max_depth > TREE_CONTEXT_MENU_MAX_INLINE_DEPTH {
            depth_items.push(MenuItem::separator());
            depth_items.push(
                MenuItem::action(label_of(TreeContextMenuLabel::DepthLevel {
                    depth: ctx.max_depth,
                    is_deepest_overflow: true,
                }))
                .with_id(TreeViewContextAction::ExpandToDepth(ctx.max_depth).menu_id()),
            );
        }
        items.push(
            MenuItem::action(label_of(TreeContextMenuLabel::ExpandToDepthSubmenu))
                .with_id(TREE_CONTEXT_MENU_EXPAND_DEPTH_SUBMENU_ID)
                .with_submenu(depth_items),
        );
    }

    items
}

const TREE_VIEW_ACCEPTED_TYPES: &[DragTypeId] = &[DragTypeId::Files];

#[derive(Clone, Debug, PartialEq)]
pub struct TreeViewDropTarget {
    pub target_id: DropTargetId,
    pub label: String,
    pub highlight_rect: Option<Rect>,
    pub safety: DropSafetyClass,
    pub read_only: bool,
}

impl TreeViewDropTarget {
    #[must_use]
    pub fn new(target_id: DropTargetId, label: impl Into<String>) -> Self {
        Self {
            target_id,
            label: label.into(),
            highlight_rect: None,
            safety: DropSafetyClass::Mutating,
            read_only: false,
        }
    }

    #[must_use]
    pub const fn with_safety(mut self, safety: DropSafetyClass) -> Self {
        self.safety = safety;
        self
    }

    #[must_use]
    pub const fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }
}

impl DropTarget for TreeViewDropTarget {
    fn accepted_types(&self) -> &[DragTypeId] {
        TREE_VIEW_ACCEPTED_TYPES
    }

    fn negotiate(&self, payload: &DragPayload, ctx: &DropContext) -> DropResponse {
        if payload.files().is_none_or(<[std::path::PathBuf]>::is_empty) {
            return DropResponse::Ignore;
        }
        if self.read_only {
            return DropResponse::Reject {
                reason: "Target node is read-only".to_owned(),
            };
        }
        let effect = resolve_file_drop_effect(ctx.modifiers, ctx.same_volume);
        DropResponse::Accept {
            effect,
            target_label: self.label.clone(),
            highlight_rect: self
                .highlight_rect
                .map(|r| [r.origin.x, r.origin.y, r.size.x, r.size.y]),
            safety: self.safety,
        }
    }
}

impl crate::skeleton::SkeletonDerivable for TreeViewDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(self.row_height);
        crate::skeleton::SkeletonPreset::Tree {
            rows: viewport.estimated_rows.unwrap_or(0),
            row_height,
            indent_px: self.indent,
            gap: 4.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(id: u64) -> TreeRow {
        TreeRow::new(id, 0, true)
    }

    fn leaf(id: u64, depth: u16) -> TreeRow {
        TreeRow::new(id, depth, false)
    }

    fn children(id: u64) -> Vec<TreeRow> {
        match id {
            1 => vec![leaf(11, 1), leaf(12, 1)],
            2 => vec![leaf(21, 1)],
            _ => Vec::new(),
        }
    }

    fn state() -> TreeViewState {
        let mut state = TreeViewState::new(TREE_ROW);
        state.rebuild(&[root(1), root(2)], children);
        state
    }

    #[test]
    fn tree_row_trailing_icon_and_hidden_expand_chevron_work_per_node() {
        let mut state = state();
        state.set_row_trailing_icon(1, Some(FluentIcon::Pin));
        state.set_row_hide_expand_chevron(1, true);

        let opts1 = state.row_options(1);
        assert_eq!(opts1.trailing_icon, Some(FluentIcon::Pin));
        assert!(opts1.hide_expand_chevron);
        assert_eq!(state.row_options(2), TreeRowOptions::default());

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, 200.0)).with_navigation_pane(true);
        let rows = state.rows(&desc);
        let tokens = TreeViewTokens::navigation_pane();

        let pinned_out = emit_tree_row_with_options(
            &desc,
            &rows[0],
            TreeRowIcon::fluent(FluentIcon::Folder),
            opts1,
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        let toggle_key = tree_toggle_node(rows[0].row.id);
        assert!(
            !pinned_out.sub_hits.iter().any(|h| h.node == toggle_key),
            "hidden expand chevron must not register toggle hit region"
        );
        assert_eq!(
            pinned_out.a11y.as_ref().and_then(|a| a.expanded),
            None,
            "hidden expand chevron must clear a11y.expanded"
        );

        let trailing_rect = tree_row_trailing_icon_rect(rows[0].rect);
        assert!(trailing_rect.origin.x > rows[0].rect.center().x);
        assert!(trailing_rect.max().x <= rows[0].rect.max().x);
        assert!(
            pinned_out.icons.iter().any(|c| {
                c.source == IconSource::fluent(FluentIcon::Pin)
                    && c.options.size == Some(TREE_TRAILING_ICON_SIZE)
                    && c.rect.center().x >= trailing_rect.origin.x - 1.0
                    && c.rect.center().x <= trailing_rect.max().x + 1.0
            }),
            "trailing Pin icon command must be emitted in the trailing icon rect"
        );

        let w_plain = tree_row_label_max_width(&desc, 0, true, false);
        let w_pinned = tree_row_label_max_width(&desc, 0, true, true);
        assert!(w_pinned < w_plain);

        let normal_out = emit_tree_row_with_options(
            &desc,
            &rows[1],
            TreeRowIcon::fluent(FluentIcon::Folder),
            state.row_options(2),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        assert!(
            normal_out
                .sub_hits
                .iter()
                .any(|h| h.node == tree_toggle_node(rows[1].row.id))
        );
        assert_eq!(
            normal_out.a11y.as_ref().and_then(|a| a.expanded),
            Some(false)
        );
    }

    #[test]
    fn a_collapsed_tree_flattens_to_its_roots() {
        let state = state();
        assert_eq!(state.row_count(), 2);
        assert_eq!(state.row(1).expect("root visible").depth, 0);
    }

    #[test]
    fn expanding_a_root_adds_its_children() {
        let mut state = state();
        assert!(state.set_expanded(1, true, &[root(1), root(2)], children));
        assert_eq!(state.row_count(), 4);
        assert_eq!(state.parent_of(11), Some(1));
        assert!(!state.set_expanded(1, true, &[root(1), root(2)], children));
    }

    #[test]
    fn only_visible_rows_are_instantiated() {
        let mut state = TreeViewState::new(TREE_ROW);
        let kids: Vec<TreeRow> = (100..10_100).map(|id| leaf(id, 1)).collect();
        state.rebuild(
            &[root(1)],
            move |id| if id == 1 { kids.clone() } else { Vec::new() },
        );
        state.set_expanded(1, true, &[root(1)], move |id| {
            if id == 1 {
                (100..10_100).map(|id| leaf(id, 1)).collect()
            } else {
                Vec::new()
            }
        });
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 300.0, 260.0));
        let rows = state.rows(&desc);
        assert!(
            rows.len() <= 40,
            "a 10k-row tree must instantiate a viewport budget, got {}",
            rows.len()
        );
        assert!(rows.len() >= desc.visible_capacity());
    }

    #[test]
    fn scrolling_moves_the_window_without_growing_it() {
        let mut state = TreeViewState::new(TREE_ROW);
        let kids: Vec<TreeRow> = (100..10_100).map(|id| leaf(id, 1)).collect();
        let roots = [root(1)];
        state.rebuild(&roots, |_| kids.clone());
        state.set_expanded(1, true, &roots, |_| kids.clone());
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 300.0, 260.0));
        let first = state.rows(&desc).len();
        state.scroll_by(&desc, 2600.0);
        state.scroll.jump_to(
            &desc.scroll_desc(state.row_count()),
            unbound_math::Vec2::new(0.0, 2600.0),
        );
        let moved = state.rows(&desc);
        assert!(
            moved.len() <= 40,
            "scrolling must not grow the live set, got {}",
            moved.len()
        );
        assert!(
            (moved.len() as isize - first as isize).abs() <= 1,
            "the window keeps roughly the same size"
        );
        assert!(moved[0].item > 0);
    }

    #[test]
    fn selection_replaces_or_extends() {
        let mut state = state();
        assert!(state.select(1, false));
        assert!(state.select(2, true));
        assert_eq!(state.selected.len(), 2);
        assert!(state.select(2, true));
        assert_eq!(state.selected.len(), 1);
        state.clear_selection();
        assert!(state.selected.is_empty());
    }

    #[test]
    fn focus_steps_clamp_at_the_ends() {
        let mut state = state();
        assert!(state.focus_step(1));
        assert_eq!(state.focused, Some(2));
        assert!(state.focus_step(10));
        assert_eq!(state.focused, Some(2));
    }

    #[test]
    fn arrow_left_collapses_then_jumps_to_the_parent() {
        let roots = [root(1), root(2)];
        let mut state = TreeViewState::new(TREE_ROW);
        state.rebuild(&roots, children);
        state.set_expanded(1, true, &roots, children);
        state.select(11, false);
        assert!(state.focus_parent_or_collapse(&roots, children));
        assert_eq!(state.focused, Some(1));
        assert!(state.focus_parent_or_collapse(&roots, children));
        assert!(!state.tree.is_expanded(1));
        assert!(!state.focus_parent_or_collapse(&roots, children));
    }

    #[test]
    fn arrow_right_expands_then_enters_the_first_child() {
        let mut state = state();
        let roots = [root(1), root(2)];
        state.select(1, false);
        assert!(state.expand_or_first_child(&roots, children));
        assert!(state.tree.is_expanded(1));
        assert!(state.expand_or_first_child(&roots, children));
        assert_eq!(state.focused, Some(11));
        assert!(!state.expand_or_first_child(&roots, children));
    }

    #[test]
    fn rename_opens_with_the_current_title_and_commits() {
        let mut state = state();
        assert!(state.begin_rename(1, "Project"));
        assert_eq!(state.rename_editor().expect("editor").text(), "Project");
        let (id, title) = state.finish_rename().expect("committed");
        assert_eq!(id, 1);
        assert_eq!(title, "Project");
        assert!(state.rename_editor().is_none());
        assert!(!state.begin_rename(999, "missing"));
    }

    #[test]
    fn a_row_is_pickable_and_reports_its_depth() {
        let mut state = state();
        let roots = [root(1), root(2)];
        state.set_expanded(1, true, &roots, children);
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 300.0, 260.0));
        let rows = state.rows(&desc);
        let child = rows
            .iter()
            .find(|row| row.row.id == 11)
            .expect("child visible");
        let output = emit_tree_row(
            &desc,
            child,
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        let hit = output.hit.expect("a row is pickable");
        assert_eq!(hit.node, 11);
        let a11y = output.a11y.expect("a row is reachable");
        assert_eq!(a11y.role, Role::TreeItem);
        assert_eq!(a11y.level, 2);
    }

    #[test]
    fn an_expanded_row_reports_expansion() {
        let mut state = state();
        let roots = [root(1), root(2)];
        state.set_expanded(1, true, &roots, children);
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 300.0, 260.0));
        let rows = state.rows(&desc);
        let parent = rows.iter().find(|row| row.row.id == 1).expect("root");
        let output = emit_tree_row(
            &desc,
            parent,
            true,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        let a11y = output.a11y.expect("reachable");
        assert_eq!(a11y.expanded, Some(true));
        assert!(a11y.selected);
    }

    #[test]
    fn a_selected_row_uses_the_selected_token() {
        let state = state();
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 300.0, 260.0));
        let rows = {
            let mut state = state;
            state.rows(&desc)
        };
        let tokens = TreeViewTokens::standard();
        let output = emit_tree_row(&desc, &rows[0], true, ControlState::default(), &[], tokens);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.row_selected.raw() as u32
        );
    }

    #[test]
    fn occurrence_key_isolates_duplicate_logical_nodes_in_tree_view() {
        let quick = TreeRow::new(100, 0, true).with_logical_id(500);
        let drive = TreeRow::new(200, 0, true).with_logical_id(500);
        let kids = |occurrence_key: u64| match occurrence_key {
            100 => vec![TreeRow::new(101, 1, false).with_logical_id(501)],
            200 => vec![TreeRow::new(201, 1, false).with_logical_id(501)],
            _ => Vec::new(),
        };
        let mut state = TreeViewState::new_with_density(TreeViewDensity::Compact);
        state.rebuild(&[quick, drive], kids);
        assert!(state.set_expanded(100, true, &[quick, drive], kids));
        assert!(state.select(100, false));

        assert!(state.tree.is_expanded(100));
        assert!(!state.tree.is_expanded(200));
        assert!(state.selected.contains(&100));
        assert!(!state.selected.contains(&200));
        assert_eq!(state.row_count(), 3);
    }

    #[test]
    fn lazy_expand_emits_single_request_and_suppresses_reentry() {
        let mut state = TreeViewState::new_with_density(TreeViewDensity::Compact);
        let unloaded = TreeRow::new(300, 0, true)
            .with_logical_id(900)
            .with_loaded(false);
        let kids = |id: u64| {
            if id == 300 {
                vec![TreeRow::new(301, 1, false).with_logical_id(901)]
            } else {
                Vec::new()
            }
        };

        state.rebuild(&[unloaded], kids);
        assert!(state.request_expand(300));
        assert!(
            !state.request_expand(300),
            "duplicate expand must be suppressed"
        );
        assert!(state.tree.is_expanded(300));

        let events = state.drain_events();
        assert_eq!(
            events,
            vec![TreeViewEvent::ExpandRequested {
                occurrence_key: 300,
                logical_id: 900,
            }]
        );

        let loading = unloaded.with_loading(true);
        state.rebuild(&[loading], kids);
        assert_eq!(state.row_count(), 1);
        assert!(!state.request_expand(300));
        assert!(state.drain_events().is_empty());

        let loaded = unloaded.with_loaded(true).with_loading(false);
        state.rebuild(&[loaded], kids);
        assert_eq!(state.row_count(), 2);
    }

    #[test]
    fn compact_density_uses_28px_rows_and_emits_icon_slots() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact);
        assert_eq!(desc.density, TreeViewDensity::Compact);
        assert!((desc.row_height - TREE_ROW_COMPACT).abs() < f32::EPSILON);

        let mut state = TreeViewState::new_with_density(TreeViewDensity::Compact);
        state.set_row_icon(1, TreeRowIcon::fluent(FluentIcon::Folder));
        state.set_row_icon(2, TreeRowIcon::external_texture(77));
        state.rebuild(&[root(1), root(2)], children);
        let rows = state.rows(&desc);
        assert_eq!(rows.len(), 2);
        assert!((rows[0].rect.size.y - 28.0).abs() < f32::EPSILON);

        let vec_out = emit_tree_row_with_icon(
            &desc,
            &rows[0],
            state.row_icon(1),
            true,
            ControlState::default(),
            &[],
            TreeViewTokens::navigation_pane(),
        );
        let base_out = emit_tree_row(
            &desc,
            &rows[0],
            true,
            ControlState::default(),
            &[],
            TreeViewTokens::navigation_pane(),
        );
        assert!(vec_out.icons.len() > base_out.icons.len());

        let tex_out = emit_tree_row_with_icon(
            &desc,
            &rows[1],
            state.row_icon(2),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::navigation_pane(),
        );
        assert!(
            tex_out
                .icons
                .iter()
                .any(|c| c.source == IconSource::external_texture(77))
        );
    }

    #[test]
    fn tree_row_keeps_constant_primitives_across_24_states() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact);
        let row = TreeViewRow {
            row: TreeRow::new(1, 1, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let tokens = TreeViewTokens::navigation_pane();
        for icon in [
            TreeRowIcon::None,
            TreeRowIcon::fluent(FluentIcon::Folder),
            TreeRowIcon::external_texture(42),
        ] {
            let base = emit_tree_row_with_icon(
                &desc,
                &row,
                icon.clone(),
                false,
                ControlState::default(),
                &[],
                tokens,
            )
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
                            let count = emit_tree_row_with_icon(
                                &desc,
                                &row,
                                icon.clone(),
                                selected,
                                control,
                                &[],
                                tokens,
                            )
                            .primitives
                            .len();
                            assert_eq!(
                                count, base,
                                "primitive count changed for {icon:?} {control:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn navigation_pane_hides_indent_guides_and_selection_indicator() {
        let std_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact);
        let nav_desc = std_desc.clone().with_navigation_pane(true);
        assert!(nav_desc.navigation_pane);
        assert!(!nav_desc.indent_guides);
        assert!(!nav_desc.selection_indicator);

        let row = TreeViewRow {
            row: TreeRow::new(11, 2, false),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let tokens = TreeViewTokens::navigation_pane();
        let std_out = emit_tree_row_with_icon(
            &std_desc,
            &row,
            TreeRowIcon::None,
            true,
            ControlState::default(),
            &[],
            tokens,
        );
        let nav_out = emit_tree_row_with_icon(
            &nav_desc,
            &row,
            TreeRowIcon::None,
            true,
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(nav_out.primitives.len() + 3, std_out.primitives.len());
        assert!(
            !nav_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Line),
            "navigation pane must not emit vertical indent guide lines"
        );
        assert!(
            !nav_out
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == Token::PRIMARY.raw() as u32),
            "navigation pane must not emit primary selection indicator pill"
        );
        assert_eq!(
            nav_out.primitives[0].fill_token_or_uv,
            tokens.row_selected.raw() as u32
        );
        assert_eq!(tokens.background, Token::NAV_BG);
        assert_eq!(tokens.row_selected, Token::NAV_SELECTED);

        let custom_desc = nav_desc
            .with_indent_guides(true)
            .with_selection_indicator(true);
        assert!(custom_desc.indent_guides);
        assert!(custom_desc.selection_indicator);
    }

    #[test]
    fn row_labels_and_dividers_can_be_stored_and_emitted() {
        let mut state = state();
        assert_eq!(state.row_label(1), None);
        state.set_row_label(1, "Quick Access");
        state.set_row_label(2, "This PC");
        assert_eq!(state.row_label(1), Some("Quick Access"));
        assert_eq!(state.row_label(2), Some("This PC"));

        assert!(!state.has_row_divider_before(2));
        state.set_row_divider_before(2, true);
        assert!(state.has_row_divider_before(2));

        let desc =
            TreeViewDesc::new(Rect::new(16.0, 80.0, 240.0, 160.0)).with_navigation_pane(true);
        let rows = state.rows(&desc);
        let row2 = rows.iter().find(|r| r.row.id == 2).expect("row 2 visible");
        let div_out = emit_tree_row_divider(&desc, row2, TreeViewTokens::navigation_pane());
        assert_eq!(div_out.primitives.len(), 1);
        let prim = &div_out.primitives[0];
        assert_eq!(prim.fill_token_or_uv, Token::DIVIDER.raw() as u32);
        assert!((prim.local_pos[0] - (row2.rect.origin.x + 12.0)).abs() < 0.01);
        assert!(
            (prim.local_pos[1] - (row2.rect.origin.y - TREE_DIVIDER_HEIGHT * 0.5)).abs() < 0.01
        );
        assert!((prim.size[0] - (row2.rect.size.x - 24.0)).abs() < 0.01);
        assert!((prim.size[1] - 1.0).abs() < 0.01);

        state.set_row_divider_before(2, false);
        assert!(!state.has_row_divider_before(2));
        state.set_row_divider_before(2, true);
        state.clear_row_dividers();
        assert!(!state.has_row_divider_before(2));
        state.clear_row_labels();
        assert_eq!(state.row_label(1), None);
    }

    #[test]
    fn hover_at_tracks_single_row_and_respects_nonzero_origin() {
        let mut state = TreeViewState::new_with_density(TreeViewDensity::Compact);
        state.rebuild(&[root(1), root(2)], children);
        let desc = TreeViewDesc::new(Rect::new(24.0, 100.0, 220.0, 140.0))
            .with_density(TreeViewDensity::Compact)
            .with_navigation_pane(true);

        let rows = state.rows(&desc);
        assert_eq!(rows.len(), 2);
        assert!((rows[0].rect.origin.x - 24.0).abs() < f32::EPSILON);
        assert!((rows[0].rect.origin.y - 100.0).abs() < f32::EPSILON);
        assert!((rows[1].rect.origin.y - 128.0).abs() < f32::EPSILON);

        assert_eq!(state.hover_at(&desc, Vec2::new(60.0, 110.0)), Some(1));
        assert_eq!(state.hovered_row(), Some(1));

        assert_eq!(state.hover_at(&desc, Vec2::new(60.0, 136.0)), Some(2));
        assert_eq!(state.hovered_row(), Some(2));

        assert_eq!(state.hover_at(&desc, Vec2::new(60.0, 50.0)), None);
        assert_eq!(state.hovered_row(), None);

        assert_eq!(state.hover_at(&desc, Vec2::new(60.0, 110.0)), Some(1));
        state.clear_hover();
        assert_eq!(state.hovered_row(), None);
    }

    #[test]
    fn pressed_tree_row_uses_pressed_token_for_both_unselected_and_selected() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact)
            .with_navigation_pane(true);
        let row = TreeViewRow {
            row: TreeRow::new(1, 0, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let tokens = TreeViewTokens::navigation_pane();
        let pressed_ctrl = ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        };

        let unselected_pressed = emit_tree_row_with_icon(
            &desc,
            &row,
            TreeRowIcon::None,
            false,
            pressed_ctrl,
            &[],
            tokens,
        );
        assert_eq!(
            unselected_pressed.primitives[0].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );

        let selected_pressed = emit_tree_row_with_icon(
            &desc,
            &row,
            TreeRowIcon::None,
            true,
            ControlState {
                selected: true,
                ..pressed_ctrl
            },
            &[],
            tokens,
        );
        assert_eq!(
            selected_pressed.primitives[0].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );

        let disabled_pressed = emit_tree_row_with_icon(
            &desc,
            &row,
            TreeRowIcon::None,
            false,
            ControlState {
                disabled: true,
                ..pressed_ctrl
            },
            &[],
            tokens,
        );
        assert_eq!(
            disabled_pressed.primitives[0].fill_token_or_uv,
            u32::from(tokens.row.raw())
        );
    }

    #[test]
    fn tree_row_icon_alias_uses_token_none_and_disabled_opacity_for_external_texture() {
        let icon: TreeRowIcon = WidgetIcon::external_texture(88);
        assert_eq!(icon, TreeRowIcon::external_texture(88));

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact);
        let row = TreeViewRow {
            row: TreeRow::new(1, 0, false),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let tokens = TreeViewTokens::navigation_pane();

        let mut atlas = unbound_icons::IconAtlas::new();
        atlas.begin_frame(1);

        let mut normal = emit_tree_row_with_icon(
            &desc,
            &row,
            icon.clone(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        assert!(
            normal
                .icons
                .iter()
                .any(|cmd| cmd.source == IconSource::external_texture(88) && !cmd.options.disabled),
            "normal tree row must emit deferred external texture IconDrawCommand"
        );
        crate::icon_renderer::IconEmitContext::new(&mut atlas, 1.0)
            .resolve_widget_output(&mut normal, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert!(normal.icons.is_empty());
        let img = normal
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Image)
            .expect("external texture image primitive");
        assert_eq!(img.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(img.border_token_or_tex, 88);
        assert!((img.opacity() - 1.0).abs() < 0.01);

        let mut disabled = emit_tree_row_with_icon(
            &desc,
            &row,
            icon,
            false,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert!(
            disabled
                .icons
                .iter()
                .any(|cmd| cmd.source == IconSource::external_texture(88) && cmd.options.disabled),
            "disabled tree row must emit deferred external texture IconDrawCommand with disabled=true"
        );
        crate::icon_renderer::IconEmitContext::new(&mut atlas, 1.0)
            .resolve_widget_output(&mut disabled, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert!(disabled.icons.is_empty());
        let disabled_img = disabled
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Image)
            .expect("disabled external texture image primitive");
        assert_eq!(disabled_img.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(disabled_img.border_token_or_tex, 88);
        assert!((disabled_img.opacity() - crate::WINUI_DISABLED_OPACITY).abs() < 0.02);
    }

    #[test]
    fn tree_row_capsule_and_icons_layer_strictly_above_tree_background() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 200.0)).with_navigation_pane(true);
        let tokens = TreeViewTokens::navigation_pane();
        let bg_out = emit_tree_background(&desc, tokens);
        let bg_z = bg_out.primitives[0].depth_u16();

        let row = TreeViewRow {
            row: TreeRow::new(1, 0, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let row_out = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::fluent(FluentIcon::FolderOpen),
            TreeRowOptions::new().with_trailing_icon(Some(FluentIcon::Pin)),
            true,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );

        let capsule = row_out.primitives[0];
        assert!(
            capsule.depth_u16() > bg_z,
            "tree row capsule must sit strictly above tree background"
        );
        let content_prims: Vec<_> = row_out.primitives[1..row_out.primitives.len() - 1]
            .iter()
            .copied()
            .filter(|p| p.prim_type() != PrimType::Stroke)
            .collect();
        assert!(!content_prims.is_empty());
        for prim in content_prims {
            assert!(prim.depth_u16() >= capsule.depth_u16());
            assert_eq!(
                (prim.prim_type_and_flags >> 16) & 0x7,
                u32::from(SubElement::Content as u8)
            );
        }
        assert_eq!(row_out.icons.len(), 2);
        for cmd in &row_out.icons {
            assert!(cmd.options.z >= capsule.depth_u16());
        }
    }

    #[test]
    fn divider_occupies_independent_14px_row_height_and_shifts_following_rows() {
        let mut state = TreeViewState::new_with_density(TreeViewDensity::Standard);
        state.rebuild(&[root(1), root(2), root(3)], |_| Vec::new());
        let desc = TreeViewDesc::new(Rect::new(0.0, 20.0, 240.0, 300.0))
            .with_density(TreeViewDensity::Standard)
            .with_navigation_pane(true);

        let base_height = state.content_height();
        assert!((base_height - TREE_ROW * 3.0).abs() < f32::EPSILON);

        state.set_row_divider_before(2, true);
        assert!(
            (state.content_height() - (base_height + TREE_DIVIDER_HEIGHT)).abs() < f32::EPSILON
        );

        let rows = state.rows(&desc);
        assert_eq!(rows.len(), 3);
        assert!((rows[0].rect.origin.y - 20.0).abs() < f32::EPSILON);
        assert!(
            (rows[1].rect.origin.y - (20.0 + TREE_ROW + TREE_DIVIDER_HEIGHT)).abs() < f32::EPSILON
        );
        assert!(
            (rows[2].rect.origin.y - (20.0 + TREE_ROW * 2.0 + TREE_DIVIDER_HEIGHT)).abs()
                < f32::EPSILON
        );

        let div_out = emit_tree_row_divider(&desc, &rows[1], TreeViewTokens::navigation_pane());
        let line_y = div_out.primitives[0].local_pos[1];
        assert!(line_y > rows[0].rect.max().y + 4.0);
        assert!(line_y < rows[1].rect.origin.y - 4.0);
    }

    #[test]
    fn tree_icon_gap_matches_fluent_scale() {
        assert!((10.0..=12.0).contains(&TREE_ICON_GAP));
        assert!((TREE_DIVIDER_HEIGHT - 14.0).abs() < f32::EPSILON);
        assert!((TREE_FONT_SIZE - 14.0).abs() < f32::EPSILON);

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, 200.0));
        let no_icon_x = tree_row_label_x(&desc, 0, false);
        let with_icon_x = tree_row_label_x(&desc, 0, true);
        assert!((with_icon_x - no_icon_x - (TREE_ICON_SIZE + TREE_ICON_GAP)).abs() < f32::EPSILON);
    }

    #[test]
    fn tree_view_overlay_scrollbar_emits_only_on_overflow_and_supports_drag_and_paging() {
        use crate::scroll::{
            SCROLLBAR_THUMB_IDLE_WIDTH, SCROLLBAR_THUMB_WIDTH, ScrollbarAxis, scrollbar_thumb_node,
            scrollbar_track_node,
        };

        let desc = TreeViewDesc::new(Rect::new(10.0, 20.0, 240.0, 180.0));
        let short_state = state();
        let short_bar = emit_tree_scrollbar(50, &desc, &short_state, ControlState::default());
        assert!(short_bar.is_empty());
        assert!(short_bar.output.primitives.is_empty());
        assert!(short_bar.hits.is_empty());

        let mut tall_state = TreeViewState::new(TREE_ROW);
        let roots: Vec<TreeRow> = (1..=20).map(root).collect();
        tall_state.rebuild(&roots, |_| Vec::new());

        let idle_bar = emit_tree_scrollbar(50, &desc, &tall_state, ControlState::default());
        assert_eq!(idle_bar.output.primitives.len(), 2);
        assert_eq!(idle_bar.hits.len(), 2);
        assert_eq!(idle_bar.output.primitives[0].opacity(), 0.0);
        assert!((idle_bar.output.primitives[1].size[0] - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01);
        assert!(
            idle_bar
                .hits
                .iter()
                .any(|h| h.node == scrollbar_thumb_node(50, ScrollbarAxis::Vertical))
        );
        assert!(
            idle_bar
                .hits
                .iter()
                .any(|h| h.node == scrollbar_track_node(50, ScrollbarAxis::Vertical))
        );
        let track_rect = idle_bar.track_rect.expect("overflowing track rect");
        assert!(desc.rect.contains_rect(&track_rect));

        tall_state.set_scrollbar_hovered(true);
        let hovered_bar = emit_tree_scrollbar(50, &desc, &tall_state, ControlState::default());
        assert_eq!(hovered_bar.output.primitives.len(), 2);
        assert!(hovered_bar.output.primitives[0].opacity() > 0.0);
        assert!((hovered_bar.output.primitives[1].size[0] - SCROLLBAR_THUMB_WIDTH).abs() < 0.01);

        let track_bottom_click = Vec2::new(track_rect.center().x, track_rect.max().y - 4.0);
        assert!(
            tall_state
                .reduce_scrollbar_pointer(&desc, ScrollPointerEvent::Press(track_bottom_click))
        );
        assert!(tall_state.scroll.target().y > 0.0);

        let thumb_rect = tall_state.scrollbar_desc(&desc).thumb_rect();
        let drag_start = thumb_rect.center();
        assert!(tall_state.reduce_scrollbar_pointer(&desc, ScrollPointerEvent::Press(drag_start)));
        assert!(tall_state.is_dragging_scrollbar());
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            ScrollPointerEvent::Drag(Vec2::new(drag_start.x, drag_start.y + 40.0))
        ));
        assert!(tall_state.scroll_offset() > 0.0);
        assert!(tall_state.reduce_scrollbar_pointer(&desc, ScrollPointerEvent::Release));
        assert!(!tall_state.is_dragging_scrollbar());
    }

    #[test]
    fn tree_view_search_filter_prunes_and_restores_expansion() {
        let mut st = TreeViewState::new(TREE_ROW);
        let roots = [root(1), root(2)];
        st.set_row_label(1, "Workspace");
        st.set_row_label(11, "search_box.rs");
        st.set_row_label(12, "button.rs");
        st.set_row_label(2, "Docs");
        st.set_row_label(21, "readme.md");
        st.set_expanded(2, true, &roots, children);
        assert!(st.tree.is_expanded(2));
        assert!(!st.tree.is_expanded(1));

        let snap = st.apply_search_filter("search", &roots, children);
        assert_eq!(snap.matched_order, vec![11]);
        assert!(st.tree.is_expanded(1));
        assert_eq!(st.row_count(), 2);

        st.clear_search_filter(&roots, children);
        assert!(!st.tree.is_expanded(1));
        assert!(st.tree.is_expanded(2));
        assert_eq!(st.row_count(), 3);
    }

    #[test]
    fn tree_row_shortcut_hint_arbitrates_narrow_width_and_keeps_unset_count() {
        let row = TreeViewRow {
            row: TreeRow {
                id: 42,
                logical_id: 42,
                depth: 0,
                has_children: false,
                expanded: false,
                is_loaded: true,
                is_loading: false,
            },
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW),
        };
        let wide_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 120.0));
        let base_out = emit_tree_row_with_options(
            &wide_desc,
            &row,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );

        let spec = unbound_input::parse_shortcut_str("Ctrl+K").expect("valid shortcut");
        let with_shortcut = emit_tree_row_with_options(
            &wide_desc,
            &row,
            TreeRowIcon::None,
            TreeRowOptions::new().with_shortcut(Some(spec.clone())),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        assert!(with_shortcut.primitives.len() > base_out.primitives.len());

        let narrow_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 110.0, 120.0));
        let narrow_row = TreeViewRow {
            rect: Rect::new(0.0, 0.0, 110.0, TREE_ROW),
            ..row
        };
        let narrow_out = emit_tree_row_with_options(
            &narrow_desc,
            &narrow_row,
            TreeRowIcon::None,
            TreeRowOptions::new().with_shortcut(Some(spec)),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        assert_eq!(narrow_out.primitives.len(), base_out.primitives.len());
    }

    #[test]
    fn tree_background_with_hit_emits_region_strictly_below_rows_and_toggle() {
        let mut desc = TreeViewDesc::new(Rect::new(10.0, 20.0, 260.0, 200.0))
            .with_density(TreeViewDensity::Compact)
            .with_navigation_pane(true);
        desc.z = 10;
        let tokens = TreeViewTokens::navigation_pane();

        let tree_node = 0x7001_u64;
        let bg_out = emit_tree_background_with_hit(tree_node, &desc, tokens);
        let bg_hit = bg_out.hit.expect("background must emit a HitRegion");
        assert_eq!(bg_hit.node, tree_node);
        assert_eq!(bg_hit.layer, CONTROL_LAYER);
        assert_eq!(bg_hit.z, u32::from(desc.z));
        assert_eq!(bg_hit.bounds, desc.rect);

        let row = TreeViewRow {
            row: TreeRow::new(1, 0, true),
            item: 0,
            rect: Rect::new(10.0, 20.0, 260.0, TREE_ROW_COMPACT),
        };
        let row_out = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::None,
            TreeRowOptions::default(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        let row_hit = row_out.hit.expect("row must emit a HitRegion");
        let toggle_hit = row_out
            .sub_hits
            .iter()
            .find(|h| h.node == tree_toggle_node(1))
            .expect("expandable row must emit toggle sub-control");

        let scrollbar_z = u32::from(desc.z.saturating_add(5));
        assert_eq!(row_hit.z, u32::from(desc.z) + 1);
        assert_eq!(toggle_hit.z, u32::from(desc.z) + 2);
        assert!(bg_hit.z < row_hit.z);
        assert!(row_hit.z < toggle_hit.z);
        assert!(toggle_hit.z < scrollbar_z);
    }

    #[test]
    fn context_target_state_and_row_options_round_trip() {
        let mut st = state();
        assert_eq!(st.context_target(), None);
        assert!(!st.row_options(1).context_target);
        assert!(!st.row_options(2).context_target);

        st.set_context_target(Some(2));
        assert_eq!(st.context_target(), Some(2));
        assert!(!st.row_options(1).context_target);
        assert!(st.row_options(2).context_target);

        st.set_context_target(None);
        assert_eq!(st.context_target(), None);
        assert!(!st.row_options(2).context_target);
    }

    #[test]
    fn context_target_row_highlight_is_orthogonal_to_selection_and_keeps_constant_primitives() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact);
        let row = TreeViewRow {
            row: TreeRow::new(1, 0, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let tokens = TreeViewTokens::navigation_pane();

        let idle = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        let ctx_unselected = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::None,
            TreeRowOptions::new().with_context_target(true),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        let ctx_selected = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::None,
            TreeRowOptions::new().with_context_target(true),
            true,
            ControlState {
                selected: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        let ctx_disabled = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::None,
            TreeRowOptions::new().with_context_target(true),
            false,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );

        assert_eq!(ctx_unselected.primitives.len(), idle.primitives.len());
        assert_eq!(ctx_selected.primitives.len(), idle.primitives.len());
        assert_eq!(ctx_disabled.primitives.len(), idle.primitives.len());

        let background = Rect::new(
            row.rect.origin.x + 4.0,
            row.rect.origin.y + 2.0,
            (row.rect.size.x - 8.0).max(0.0),
            (row.rect.size.y - 4.0).max(0.0),
        );
        let unsel_bg = ctx_unselected.primitives[0];
        assert_eq!(unsel_bg.fill_token_or_uv, u32::from(tokens.row_hover.raw()));
        assert_eq!(unsel_bg.border_width, 0);
        let unsel_outline = ctx_unselected
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("context target outset outline");
        assert_eq!(
            unsel_outline.border_token_or_tex,
            u32::from(tokens.focus_ring.raw())
        );
        assert_eq!(
            unsel_outline.border_width,
            unbound_math::f16::f32_to_f16(1.5)
        );
        assert!((unsel_outline.opacity() - 1.0).abs() < 0.01);
        assert!((unsel_outline.local_pos[0] - (background.origin.x - 1.5)).abs() < 1e-3);
        assert!((unsel_outline.local_pos[1] - (background.origin.y - 1.5)).abs() < 1e-3);
        assert!((unsel_outline.size[0] - (background.size.x + 3.0)).abs() < 1e-3);
        assert!((unsel_outline.size[1] - (background.size.y + 3.0)).abs() < 1e-3);
        assert_eq!(ctx_unselected.primitives[1].opacity(), 0.0);

        let sel_bg = ctx_selected.primitives[0];
        assert_eq!(
            sel_bg.fill_token_or_uv,
            u32::from(tokens.row_selected.raw())
        );
        assert_eq!(sel_bg.border_width, 0);
        let sel_outline = ctx_selected
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("selected context target outset outline");
        assert_eq!(
            sel_outline.border_token_or_tex,
            u32::from(tokens.focus_ring.raw())
        );
        assert_eq!(sel_outline.border_width, unbound_math::f16::f32_to_f16(1.5));
        assert!((sel_outline.opacity() - 1.0).abs() < 0.01);
        assert!((ctx_selected.primitives[1].opacity() - 1.0).abs() < 0.01);

        let dis_bg = ctx_disabled.primitives[0];
        assert_eq!(dis_bg.fill_token_or_uv, u32::from(tokens.row.raw()));
        assert_eq!(dis_bg.border_token_or_tex, u32::from(Token::NONE.raw()));
        assert_eq!(dis_bg.border_width, 0);
        let dis_outline = ctx_disabled
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("disabled context target keeps stroke slot");
        assert_eq!(dis_outline.opacity(), 0.0);
    }

    #[test]
    fn tree_row_opacity_and_icon_badge_propagate_and_stay_in_bounds() {
        let mut state = TreeViewState::new(28.0);
        assert!((state.row_opacity(1) - 1.0).abs() < 0.001);
        assert_eq!(state.row_icon_badge(1), None);

        state.set_row_opacity(1, 0.55);
        state.set_row_icon_badge(1, Some((FluentIcon::Lock, Some(Token::ACCENT))));
        state.set_row_trailing_icon(1, Some(FluentIcon::Pin));
        let opts = state.row_options(1);
        assert!((opts.opacity - 0.55).abs() < 0.001);
        assert_eq!(
            opts.icon_badge,
            Some((FluentIcon::Lock, Some(Token::ACCENT)))
        );

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 200.0));
        let row = TreeViewRow {
            row: TreeRow::new(1, 0, false),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, 28.0),
        };
        let label = [GlyphQuad {
            rect: Rect::new(50.0, 6.0, 12.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            msdf: false,
            color: false,
            phase: 0,
        }];
        let out = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::fluent(FluentIcon::Folder),
            opts,
            false,
            ControlState::default(),
            &label,
            TreeViewTokens::standard(),
        );
        assert_eq!(out.icons.len(), 3);
        let leading = &out.icons[0];
        let badge = &out.icons[1];
        let trailing = &out.icons[2];
        assert!((leading.options.opacity - 0.55).abs() < 0.001);
        assert!((badge.options.opacity - 1.0).abs() < 0.001);
        assert_eq!(badge.options.color, Token::ACCENT);
        assert!(badge.rect.min().x >= leading.rect.min().x);
        assert!(badge.rect.max().x <= leading.rect.max().x);
        assert!(badge.rect.max().x < trailing.rect.min().x);

        let glyph_prim = out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Glyph)
            .expect("label glyph primitive");
        assert!((glyph_prim.opacity() - 0.55).abs() < 0.02);
    }

    #[test]
    fn tree_row_trailing_color_border_highlight_and_tint_fill_emit() {
        let mut state = TreeViewState::new(28.0);
        state.set_row_trailing_icon(1, Some(FluentIcon::Pin));
        state.set_row_trailing_icon_color(1, Some(Token::ACCENT));
        state.set_row_border_highlight(1, Some(Token::PRIMARY));
        state.set_row_tint_fill(1, Some(Token::ACCENT));

        let opts = state.row_options(1);
        assert_eq!(opts.trailing_icon_color, Some(Token::ACCENT));
        assert_eq!(opts.border_highlight, Some(Token::PRIMARY));
        assert_eq!(opts.tint_fill, Some(Token::ACCENT));

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 200.0));
        let row = TreeViewRow {
            row: TreeRow::new(1, 0, false),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, 28.0),
        };
        let out = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::None,
            opts,
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].options.color, Token::ACCENT);
        assert_eq!(out.primitives[0].border_width, 0);
        assert!(out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::Stroke
                && p.border_token_or_tex == u32::from(Token::PRIMARY.raw())
                && (p.opacity() - 1.0).abs() < 0.01
        }));
        assert!(out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(Token::ACCENT.raw())
                && (p.opacity() - 0.10).abs() < 0.02
        }));
    }

    #[test]
    fn tree_view_with_section_dividers_drags_and_track_clicks_to_exact_bottom() {
        let mut state = TreeViewState::new(TREE_ROW);
        let roots: Vec<TreeRow> = (1..=30).map(|i| TreeRow::new(i, 0, false)).collect();
        state.rebuild(&roots, |_| Vec::new());
        for id in [5_u64, 12, 20, 26] {
            state.set_row_divider_before(id, true);
        }
        let mut desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, 200.0));
        desc.row_height = TREE_ROW;
        let expected_max = state.content_height_with_row_height(TREE_ROW) - 200.0;
        assert!(expected_max > 30.0 * TREE_ROW - 200.0 + 40.0);

        let bar = state.scrollbar_desc(&desc);
        let track = bar.track_rect();
        let thumb = bar.thumb_rect();
        let travel = track.height() - thumb.height();
        let start = thumb.center();
        assert!(state.reduce_scrollbar_pointer(&desc, ScrollPointerEvent::Press(start)));
        assert!(state.reduce_scrollbar_pointer(
            &desc,
            ScrollPointerEvent::Drag(Vec2::new(start.x, start.y + travel + 10.0))
        ));
        assert!(
            (state.scroll_offset() - expected_max).abs() < 1e-2,
            "TreeView with dividers must drag all the way to bottom ({expected_max}), got {}",
            state.scroll_offset()
        );
        assert!(state.reduce_scrollbar_pointer(&desc, ScrollPointerEvent::Release));

        let top_click = Vec2::new(track.center().x, track.origin.y + 2.0);
        assert!(state.reduce_scrollbar_pointer(&desc, ScrollPointerEvent::Press(top_click)));
        assert!(
            state.scroll_offset() < 1.0,
            "clicking top of track must jump directly to top, got {}",
            state.scroll_offset()
        );
        let bottom_click = Vec2::new(track.center().x, track.max().y - 2.0);
        assert!(state.reduce_scrollbar_pointer(&desc, ScrollPointerEvent::Press(bottom_click)));
        assert!(
            (state.scroll_offset() - expected_max).abs() < 1e-2,
            "clicking bottom of track must jump directly to bottom ({expected_max}), got {}",
            state.scroll_offset()
        );
    }

    #[test]
    fn drop_target_state_hit_test_and_row_options_are_decoupled_from_selected_and_hovered() {
        let mut st = state();
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, 200.0));
        st.select(1, false);
        st.hovered = Some(2);

        assert_eq!(st.drop_target(), None);
        assert!(!st.is_drop_target(1));
        assert!(!st.row_options(1).drop_target);

        let visible = st.rows(&desc);
        assert!(visible.len() >= 2);
        let row2_center = visible[1].rect.center();
        let hit = st.drop_target_at(&desc, row2_center);
        assert_eq!(hit, Some(visible[1].row.id));
        assert_eq!(st.drop_target(), Some(visible[1].row.id));
        assert!(st.is_drop_target(visible[1].row.id));
        assert!(st.row_options(visible[1].row.id).drop_target);
        assert!(!st.row_options(visible[0].row.id).drop_target);
        assert!(st.selected.contains(&1));
        assert_eq!(st.hovered, Some(2));

        assert_eq!(st.drop_target_at(&desc, Vec2::new(-10.0, -10.0)), None);
        assert_eq!(st.drop_target(), None);
        assert!(!st.row_options(visible[1].row.id).drop_target);
        assert!(st.selected.contains(&1));
        assert_eq!(st.hovered, Some(2));

        st.set_drop_target(Some(3));
        assert_eq!(st.drop_target(), Some(3));
        assert!(st.row_options(3).drop_target);
        st.clear_drop_target();
        assert_eq!(st.drop_target(), None);
        assert!(!st.row_options(3).drop_target);
    }

    #[test]
    fn drop_target_row_renders_single_row_accent_highlight_and_restores_cleanly() {
        let base_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact);
        let row1 = TreeViewRow {
            row: TreeRow::new(1, 0, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let row2 = TreeViewRow {
            row: TreeRow::new(2, 0, false),
            item: 1,
            rect: Rect::new(0.0, TREE_ROW_COMPACT, 260.0, TREE_ROW_COMPACT),
        };
        let tokens = TreeViewTokens::navigation_pane();

        let row1_idle = emit_tree_row_with_options(
            &base_desc,
            &row1,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        let row2_idle = emit_tree_row_with_options(
            &base_desc,
            &row2,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );

        let target_desc = base_desc.clone().with_drop_target(Some(2));
        let row1_with_other_target = emit_tree_row_with_options(
            &target_desc,
            &row1,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        let row2_drop_target = emit_tree_row_with_options(
            &target_desc,
            &row2,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );

        assert_eq!(row1_with_other_target.primitives, row1_idle.primitives);

        let row2_bg = Rect::new(
            row2.rect.origin.x + 4.0,
            row2.rect.origin.y + 2.0,
            (row2.rect.size.x - 8.0).max(0.0),
            (row2.rect.size.y - 4.0).max(0.0),
        );
        let bg = row2_drop_target.primitives[0];
        assert_eq!(bg.fill_token_or_uv, u32::from(tokens.row.raw()));
        assert_eq!(bg.border_width, 0);
        let drop_outline = row2_drop_target
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("drop target outset outline");
        assert_eq!(
            drop_outline.border_token_or_tex,
            u32::from(tokens.drop_target_border.raw())
        );
        assert_eq!(
            drop_outline.border_width,
            unbound_math::f16::f32_to_f16(2.0)
        );
        assert!((drop_outline.opacity() - 1.0).abs() < 0.01);
        assert!((drop_outline.local_pos[0] - (row2_bg.origin.x - 2.0)).abs() < 1e-3);
        assert!((drop_outline.local_pos[1] - (row2_bg.origin.y - 2.0)).abs() < 1e-3);
        assert!((drop_outline.size[0] - (row2_bg.size.x + 4.0)).abs() < 1e-3);
        assert!((drop_outline.size[1] - (row2_bg.size.y + 4.0)).abs() < 1e-3);
        assert!(row2_drop_target.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(tokens.drop_target_fill.raw())
                && (p.opacity() - 0.14).abs() < 0.02
        }));

        let row1_selected_drop = emit_tree_row_with_options(
            &base_desc,
            &row1,
            TreeRowIcon::None,
            TreeRowOptions::new().with_drop_target(true),
            true,
            ControlState {
                selected: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            row1_selected_drop.primitives[0].fill_token_or_uv,
            u32::from(tokens.row_selected.raw())
        );
        assert_eq!(row1_selected_drop.primitives[0].border_width, 0);
        let sel_drop_outline = row1_selected_drop
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("selected drop target outset outline");
        assert_eq!(
            sel_drop_outline.border_token_or_tex,
            u32::from(tokens.drop_target_border.raw())
        );
        assert_eq!(
            sel_drop_outline.border_width,
            unbound_math::f16::f32_to_f16(2.0)
        );
        let indicator = row1_selected_drop
            .primitives
            .iter()
            .find(|p| {
                (p.size[0] - 3.0).abs() < 0.01
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
            })
            .expect("selection indicator primitive");
        assert!((indicator.opacity() - 1.0).abs() < 0.01);

        let row2_hovered_drop = emit_tree_row_with_options(
            &base_desc,
            &row2,
            TreeRowIcon::None,
            TreeRowOptions::new().with_drop_target(true),
            false,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            row2_hovered_drop.primitives[0].fill_token_or_uv,
            u32::from(tokens.row_hover.raw())
        );
        assert_eq!(row2_hovered_drop.primitives[0].border_width, 0);
        assert!(row2_hovered_drop.primitives.iter().any(|p| {
            p.prim_type() == PrimType::Stroke
                && p.border_token_or_tex == u32::from(tokens.drop_target_border.raw())
                && (p.opacity() - 1.0).abs() < 0.01
        }));

        let row2_disabled = emit_tree_row_with_options(
            &target_desc,
            &row2,
            TreeRowIcon::None,
            TreeRowOptions::new().with_drop_target(true),
            false,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            row2_disabled.primitives[0].border_token_or_tex,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(row2_disabled.primitives[0].border_width, 0);

        let cleared_desc = target_desc.with_drop_target(None);
        let row2_restored = emit_tree_row_with_options(
            &cleared_desc,
            &row2,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(row2_restored.primitives, row2_idle.primitives);
    }

    #[test]
    fn tree_row_and_background_expose_full_a11y_semantics() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 200.0));
        let mut state = TreeViewState::new(TREE_ROW);
        state.rebuild(&[root(10), root(11)], |_| Vec::new());
        state.focused = Some(10);
        let bg =
            emit_tree_background_with_state(1, &desc, &state, TreeViewTokens::standard(), false);
        let tree_a11y = bg.a11y.expect("tree background a11y");
        assert_eq!(tree_a11y.role, Role::Tree);
        assert_eq!(tree_a11y.size_of_set, Some(2));
        assert_eq!(tree_a11y.active_descendant, Some(10));

        let row = TreeViewRow {
            row: TreeRow::new(10, 0, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, 36.0),
        };
        let opts = TreeRowOptions::new().with_label("Documents");
        let out = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::None,
            opts,
            true,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        let row_a11y = out.a11y.expect("tree row a11y");
        assert_eq!(row_a11y.role, Role::TreeItem);
        assert_eq!(row_a11y.label, "Documents");
        assert_eq!(row_a11y.level, 1);
        assert_eq!(row_a11y.pos_in_set, Some(1));
        assert_eq!(row_a11y.expanded, Some(false));
        assert!(row_a11y.actions.contains(A11yAction::Expand));
    }

    #[test]
    fn tree_row_border_highlight_emits_outset_outline_outside_background() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact);
        let row = TreeViewRow {
            row: TreeRow::new(1, 0, false),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let background = Rect::new(
            row.rect.origin.x + 4.0,
            row.rect.origin.y + 2.0,
            (row.rect.size.x - 8.0).max(0.0),
            (row.rect.size.y - 4.0).max(0.0),
        );
        let out = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::None,
            TreeRowOptions::new().with_border_highlight(Some(Token::WARNING)),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::navigation_pane(),
        );
        assert_eq!(out.primitives[0].border_width, 0);
        let outline = out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("border_highlight outset outline");
        assert_eq!(outline.border_token_or_tex, u32::from(Token::WARNING.raw()));
        assert_eq!(outline.border_width, unbound_math::f16::f32_to_f16(1.5));
        assert!((outline.opacity() - 1.0).abs() < 0.01);
        assert!((outline.local_pos[0] - (background.origin.x - 1.5)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (background.origin.y - 1.5)).abs() < 1e-3);
        assert!((outline.size[0] - (background.size.x + 3.0)).abs() < 1e-3);
        assert!((outline.size[1] - (background.size.y + 3.0)).abs() < 1e-3);
        assert_eq!(
            outline.corner_radii,
            unbound_math::f16::pack_radii([4.0 + 1.5; 4])
        );
    }

    #[test]
    fn chevron_rotation_expands_and_collapses_smoothly_and_cleans_up_on_settle() {
        let mut st = state();
        let roots = [root(1), root(2)];
        let normal = MotionPolicy::normal();

        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!(!st.has_active_chevron_animations());
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);
        assert_eq!(st.row_options(1).chevron_angle_deg, None);
        assert!(!st.step_chevron_animations(0.016, normal));

        assert!(st.set_expanded(1, true, &roots, children));
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!(st.has_active_chevron_animations());
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);
        assert_eq!(st.row_options(1).chevron_angle_deg, Some(0.0));
        assert_eq!(st.row_options(2).chevron_angle_deg, None);

        assert!(st.step_chevron_animations(0.09, normal));
        let mid_angle = st.chevron_angle_deg(1);
        assert!(
            mid_angle > 5.0 && mid_angle < 85.0,
            "expected mid-flight expand angle in (5, 85), got {mid_angle}"
        );
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert_eq!(st.row_options(1).chevron_angle_deg, Some(mid_angle));

        assert!(st.step_chevron_animations(0.10, normal));
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!(!st.has_active_chevron_animations());
        assert!((st.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);
        assert_eq!(st.row_options(1).chevron_angle_deg, None);

        assert!(!st.step_chevron_animations(0.016, normal));

        assert!(st.set_expanded(1, false, &roots, children));
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!((st.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);

        assert!(st.step_chevron_animations(0.09, normal));
        let collapse_mid = st.chevron_angle_deg(1);
        assert!(
            collapse_mid > 5.0 && collapse_mid < 85.0,
            "expected mid-flight collapse angle in (5, 85), got {collapse_mid}"
        );

        assert!(st.step_chevron_animations(0.10, normal));
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, normal));
    }

    #[test]
    fn chevron_rotation_reverses_mid_flight_from_current_angle_with_proportional_duration() {
        let mut st = state();
        let roots = [root(1), root(2)];
        let normal = MotionPolicy::normal();

        assert!(st.set_expanded(1, true, &roots, children));
        assert!(st.step_chevron_animations(0.045, normal));
        let mid = st.chevron_angle_deg(1);
        assert!(
            mid > 0.0 && mid < 90.0,
            "expected partial expand angle, got {mid}"
        );

        assert!(st.set_expanded(1, false, &roots, children));
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!(
            (st.chevron_angle_deg(1) - mid).abs() < 1e-4,
            "mid-flight reversal must start from current angle {mid}, got {}",
            st.chevron_angle_deg(1)
        );

        let scaled_duration = TREE_CHEVRON_MOTION.duration().secs() * (mid / 90.0);
        assert!(st.step_chevron_animations(scaled_duration + 0.001, normal));
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, normal));
    }

    #[test]
    fn chevron_rotation_respects_reduced_motion_and_speed_scale() {
        let mut st = state();
        let roots = [root(1), root(2)];

        let reduced = MotionPolicy::reduced();
        assert!(st.set_expanded(1, true, &roots, children));
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!(st.step_chevron_animations(0.0, reduced));
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, reduced));

        let fast = MotionPolicy::new(false, 2.0);
        assert!(st.set_expanded(1, false, &roots, children));
        assert!(st.step_chevron_animations(0.09, fast));
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, fast));

        let slow = MotionPolicy::new(false, 0.5);
        assert!(st.set_expanded(1, true, &roots, children));
        assert!(st.step_chevron_animations(0.18, slow));
        assert_eq!(st.active_chevron_animation_count(), 1);
        let slow_mid = st.chevron_angle_deg(1);
        assert!(
            slow_mid > 5.0 && slow_mid < 85.0,
            "expected slow-motion mid angle in (5, 85), got {slow_mid}"
        );
        assert!(st.step_chevron_animations(0.18, slow));
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, slow));
    }

    #[test]
    fn chevron_vector_emitter_rotates_endpoints_around_centre_and_matches_static_endpoints() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0))
            .with_density(TreeViewDensity::Compact)
            .with_navigation_pane(true);
        let tokens = TreeViewTokens::navigation_pane();
        let row_collapsed = TreeViewRow {
            row: TreeRow::new(1, 0, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW_COMPACT),
        };
        let row_expanded = TreeViewRow {
            row: TreeRow {
                expanded: true,
                ..row_collapsed.row
            },
            ..row_collapsed
        };

        let centre = [14.0 + 6.0, TREE_ROW_COMPACT * 0.5];
        let (a0, b0, c0) = tree_chevron_points(centre, 0.0);
        assert!((a0[0] - (centre[0] - 2.0)).abs() < 1e-5);
        assert!((a0[1] - (centre[1] - 4.0)).abs() < 1e-5);
        assert!((b0[0] - (centre[0] + 2.0)).abs() < 1e-5);
        assert!((b0[1] - centre[1]).abs() < 1e-5);
        assert!((c0[0] - (centre[0] - 2.0)).abs() < 1e-5);
        assert!((c0[1] - (centre[1] + 4.0)).abs() < 1e-5);

        let (a90, b90, c90) = tree_chevron_points(centre, 90.0);
        assert!((a90[0] - (centre[0] + 4.0)).abs() < 1e-5);
        assert!((a90[1] - (centre[1] - 2.0)).abs() < 1e-5);
        assert!((b90[0] - centre[0]).abs() < 1e-5);
        assert!((b90[1] - (centre[1] + 2.0)).abs() < 1e-5);
        assert!((c90[0] - (centre[0] - 4.0)).abs() < 1e-5);
        assert!((c90[1] - (centre[1] - 2.0)).abs() < 1e-5);

        let (a45, b45, c45) = tree_chevron_points(centre, 45.0);
        let base_arm_len = (4.0_f32).hypot(4.0);
        let len_ab = (b45[0] - a45[0]).hypot(b45[1] - a45[1]);
        let len_bc = (c45[0] - b45[0]).hypot(c45[1] - b45[1]);
        assert!((len_ab - base_arm_len).abs() < 1e-4);
        assert!((len_bc - base_arm_len).abs() < 1e-4);
        let r_b = (b45[0] - centre[0]).hypot(b45[1] - centre[1]);
        assert!((r_b - 2.0).abs() < 1e-4);

        let extract_curves = |out: &WidgetOutput| -> Vec<([f32; 2], [f32; 2])> {
            out.primitives
                .iter()
                .filter(|p| p.prim_type() == PrimType::Curve)
                .map(|p| {
                    let payload = out.payloads[p.extra_payload_idx as usize];
                    let start = [
                        p.local_pos[0] + payload.p0[0],
                        p.local_pos[1] + payload.p0[1],
                    ];
                    let end = [
                        p.local_pos[0] + payload.p2[0],
                        p.local_pos[1] + payload.p2[1],
                    ];
                    (start, end)
                })
                .collect()
        };

        let out_0 = emit_tree_row_with_options(
            &desc,
            &row_collapsed,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        let out_45 = emit_tree_row_with_options(
            &desc,
            &row_expanded,
            TreeRowIcon::None,
            TreeRowOptions::new().with_chevron_angle_deg(Some(45.0)),
            false,
            ControlState::default(),
            &[],
            tokens,
        );
        let out_90 = emit_tree_row_with_options(
            &desc,
            &row_expanded,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            tokens,
        );

        assert_eq!(out_0.primitives.len(), out_45.primitives.len());
        assert_eq!(out_0.primitives.len(), out_90.primitives.len());

        let curves_0 = extract_curves(&out_0);
        let curves_45 = extract_curves(&out_45);
        let curves_90 = extract_curves(&out_90);
        assert_eq!(curves_0.len(), 2);
        assert_eq!(curves_45.len(), 2);
        assert_eq!(curves_90.len(), 2);

        assert!((curves_0[0].0[0] - a0[0]).abs() < 1e-4);
        assert!((curves_0[0].1[0] - b0[0]).abs() < 1e-4);
        assert!((curves_45[0].0[0] - a45[0]).abs() < 1e-4);
        assert!((curves_45[0].0[1] - a45[1]).abs() < 1e-4);
        assert!((curves_45[0].1[0] - b45[0]).abs() < 1e-4);
        assert!((curves_45[0].1[1] - b45[1]).abs() < 1e-4);
        assert!((curves_45[1].1[0] - c45[0]).abs() < 1e-4);
        assert!((curves_45[1].1[1] - c45[1]).abs() < 1e-4);
        assert!((curves_90[0].0[0] - a90[0]).abs() < 1e-4);
        assert!((curves_90[0].1[1] - b90[1]).abs() < 1e-4);
        assert!((curves_90[1].1[0] - c90[0]).abs() < 1e-4);
    }

    #[test]
    fn chevron_rotation_preserves_virtual_tree_fixed_row_height_and_scroll_height() {
        let mut st = TreeViewState::new(TREE_ROW);
        let roots: Vec<TreeRow> = (1..=10).map(root).collect();
        let kids = |id: u64| {
            if id == 1 {
                (100..200).map(|k| leaf(k, 1)).collect()
            } else {
                Vec::new()
            }
        };
        st.rebuild(&roots, kids);
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 180.0));
        let normal = MotionPolicy::normal();

        assert!(st.set_expanded(1, true, &roots, kids));
        let expected_height = 110.0 * TREE_ROW;
        assert!((st.content_height() - expected_height).abs() < f32::EPSILON);

        for _ in 0..15 {
            let _ = st.advance_with_policy(&desc, 0.016, normal);
            assert!((st.content_height() - expected_height).abs() < f32::EPSILON);
            let rows = st.rows(&desc);
            assert!(rows.len() <= 20, "virtualization window must stay bounded");
            for r in &rows {
                assert!(
                    (r.rect.size.y - TREE_ROW).abs() < f32::EPSILON,
                    "row height must stay fixed during chevron rotation"
                );
            }
        }
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!(!st.advance_with_policy(&desc, 0.016, normal));
    }

    #[test]
    fn snap_chevron_animations_clears_active_transitions_to_settled_angles() {
        let mut st = TreeViewState::new(TREE_ROW);
        let roots = vec![root(1), root(2)];
        let kids = |id: u64| match id {
            1 => vec![leaf(11, 1)],
            2 => vec![leaf(21, 2)],
            _ => Vec::new(),
        };
        st.rebuild(&roots, kids);

        assert!(st.set_expanded(1, true, &roots, kids));
        assert!(st.has_active_chevron_animations());
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);

        st.snap_chevron_animations();
        assert!(!st.has_active_chevron_animations());
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);
        assert!((st.chevron_angle_deg(2) - 0.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, MotionPolicy::normal()));
    }

    #[test]
    fn sync_expanded_animated_skips_animation_for_cold_or_unseen_rows() {
        let normal = MotionPolicy::normal();

        let mut cold = TreeViewState::new(TREE_ROW);
        assert!(cold.sync_expanded_animated(1, true));
        assert!(cold.tree.is_expanded(1));
        assert_eq!(cold.active_chevron_animation_count(), 0);
        assert!(!cold.has_active_chevron_animations());
        assert!((cold.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);
        assert!(cold.drain_events().is_empty());
        assert!(!cold.step_chevron_animations(0.016, normal));

        assert!(!cold.sync_expanded_animated(1, true));
        assert_eq!(cold.active_chevron_animation_count(), 0);

        let mut st = state();
        let _ = st.drain_events();
        assert!(st.row(11).is_none());
        assert!(st.sync_expanded_animated(11, true));
        assert!(st.tree.is_expanded(11));
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!(!st.has_active_chevron_animations());
        assert!(st.drain_events().is_empty());

        assert!(!st.sync_expanded_animated(999, false));
        assert_eq!(st.active_chevron_animation_count(), 0);
    }

    #[test]
    fn sync_expanded_animated_animates_existing_row_without_emitting_events() {
        let mut st = state();
        let normal = MotionPolicy::normal();
        let _ = st.drain_events();

        assert!(st.row(1).is_some());
        assert!(st.sync_expanded_animated(1, true));
        assert!(st.tree.is_expanded(1));
        assert!(st.drain_events().is_empty());
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!(st.has_active_chevron_animations());
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);

        assert!(st.step_chevron_animations(0.09, normal));
        let expand_mid = st.chevron_angle_deg(1);
        assert!(
            expand_mid > 0.0 && expand_mid < 90.0,
            "expected mid-flight expand angle in (0, 90), got {expand_mid}"
        );
        assert!(st.has_active_chevron_animations());

        assert!(st.step_chevron_animations(0.10, normal));
        assert!(!st.has_active_chevron_animations());
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, normal));

        assert!(st.sync_expanded_animated(1, false));
        assert!(!st.tree.is_expanded(1));
        assert!(st.drain_events().is_empty());
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!((st.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);

        assert!(st.step_chevron_animations(0.09, normal));
        let collapse_mid = st.chevron_angle_deg(1);
        assert!(
            collapse_mid > 0.0 && collapse_mid < 90.0,
            "expected mid-flight collapse angle in (0, 90), got {collapse_mid}"
        );

        assert!(st.step_chevron_animations(0.10, normal));
        assert!(!st.has_active_chevron_animations());
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, normal));
    }

    #[test]
    fn sync_expanded_animated_same_state_mid_flight_preserves_ongoing_tween() {
        let mut st = state();
        let normal = MotionPolicy::normal();
        let _ = st.drain_events();

        assert!(st.sync_expanded_animated(1, true));
        assert!(st.step_chevron_animations(0.045, normal));
        let angle_before = st.chevron_angle_deg(1);
        assert!(
            angle_before > 0.0 && angle_before < 90.0,
            "expected mid-flight angle in (0, 90), got {angle_before}"
        );

        assert!(!st.sync_expanded_animated(1, true));
        assert!(st.has_active_chevron_animations());
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!(
            (st.chevron_angle_deg(1) - angle_before).abs() < f32::EPSILON,
            "redundant same-state sync must preserve current angle {angle_before}, got {}",
            st.chevron_angle_deg(1)
        );
        assert!(st.drain_events().is_empty());

        assert!(st.step_chevron_animations(0.045, normal));
        let angle_after = st.chevron_angle_deg(1);
        assert!(
            angle_after > angle_before && angle_after < 90.0,
            "expected continued angle progress beyond {angle_before}, got {angle_after}"
        );

        assert!(st.step_chevron_animations(0.10, normal));
        assert!(!st.has_active_chevron_animations());
        assert!((st.chevron_angle_deg(1) - 90.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, normal));
    }

    #[test]
    fn sync_expanded_animated_reverses_mid_flight_with_proportional_duration() {
        let mut st = state();
        let normal = MotionPolicy::normal();
        let _ = st.drain_events();

        assert!(st.sync_expanded_animated(1, true));
        assert!(st.step_chevron_animations(0.045, normal));
        let mid = st.chevron_angle_deg(1);
        assert!(
            mid > 0.0 && mid < 90.0,
            "expected partial expand angle in (0, 90), got {mid}"
        );

        assert!(st.sync_expanded_animated(1, false));
        assert!(!st.tree.is_expanded(1));
        assert!(st.drain_events().is_empty());
        assert_eq!(st.active_chevron_animation_count(), 1);
        assert!(
            (st.chevron_angle_deg(1) - mid).abs() < 1e-4,
            "mid-flight reversal must keep angle continuity at {mid}, got {}",
            st.chevron_angle_deg(1)
        );

        let full_duration = TREE_CHEVRON_MOTION.duration().secs();
        let scaled_duration = full_duration * (mid / 90.0);
        assert!(scaled_duration < full_duration);

        assert!(st.step_chevron_animations(scaled_duration * 0.5, normal));
        let reverse_mid = st.chevron_angle_deg(1);
        assert!(
            reverse_mid > 0.0 && reverse_mid < mid,
            "expected reverse progress in (0, {mid}), got {reverse_mid}"
        );
        assert!(st.has_active_chevron_animations());

        assert!(st.step_chevron_animations(scaled_duration * 0.5 + 0.001, normal));
        assert!(!st.has_active_chevron_animations());
        assert_eq!(st.active_chevron_animation_count(), 0);
        assert!((st.chevron_angle_deg(1) - 0.0).abs() < f32::EPSILON);
        assert!(!st.step_chevron_animations(0.016, normal));
    }
    #[test]
    fn tree_row_opacity_modulates_all_row_primitives() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 200.0))
            .with_indent_guides(true)
            .with_selection_indicator(true);
        let row = TreeViewRow {
            row: TreeRow::new(7, 2, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW),
        };
        let label = [GlyphQuad {
            rect: Rect::new(70.0, 8.0, 12.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            msdf: false,
            color: false,
            phase: 0,
        }];
        let opts = TreeRowOptions::new()
            .with_opacity(0.4)
            .with_tint_fill(Some(Token::PRIMARY))
            .with_border_highlight(Some(Token::ACCENT))
            .with_trailing_icon(Some(FluentIcon::Pin));
        let out = emit_tree_row_with_options(
            &desc,
            &row,
            TreeRowIcon::fluent(FluentIcon::Folder),
            opts,
            true,
            ControlState::default(),
            &label,
            TreeViewTokens::standard(),
        );
        assert!(out.primitives.len() >= 9);
        assert!((out.primitives[0].opacity() - 0.4).abs() < 0.02);
        assert!((out.primitives[1].opacity() - 0.04).abs() < 0.02);
        assert!((out.primitives[2].opacity() - 0.4).abs() < 0.02);
        assert!((out.primitives[3].opacity() - 0.4).abs() < 0.02);
        for guide in out.primitives.iter().filter(|p| p.prim_type() == PrimType::Line) {
            assert!((guide.opacity() - 0.4).abs() < 0.02);
        }
        for curve in out.primitives.iter().filter(|p| p.prim_type() == PrimType::Curve) {
            assert!((curve.opacity() - 0.4).abs() < 0.02);
        }
        for glyph in out.primitives.iter().filter(|p| p.prim_type() == PrimType::Glyph) {
            assert!((glyph.opacity() - 0.4).abs() < 0.02);
        }
        assert_eq!(out.icons.len(), 2);
        assert!((out.icons[0].options.opacity - 0.4).abs() < 0.001);
        assert!((out.icons[1].options.opacity - 0.4).abs() < 0.001);
    }

    #[test]
    fn subtree_expand_collapse_clip_slide_displacement_and_reversal() {
        let mut st = state();
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 240.0));
        let normal = MotionPolicy::normal();
        let _ = st.rows(&desc);

        assert!(st.set_expanded(1, true, &[root(1), root(2)], children));
        assert_eq!(st.active_subtree_transition_count(), 1);
        assert!(st.step_animations(0.06, normal));

        let child_effect = st.row_render_effect(&desc, 1);
        assert!(
            child_effect.y_offset < 0.0 && child_effect.y_offset > TREE_SUBTREE_SLIDE_OFFSET_Y,
            "expanding child must have subtle -6px..0 slide, got {}",
            child_effect.y_offset
        );
        assert!(
            child_effect.opacity > 0.0 && child_effect.opacity < 1.0,
            "expanding child must fade in, got {}",
            child_effect.opacity
        );
        let clip = child_effect.clip_rect.expect("expanding child must have clip rect");
        assert!(clip.height() > 0.0 && clip.height() < 2.0 * TREE_ROW);

        let sibling_effect = st.row_render_effect(&desc, 3);
        assert!(
            sibling_effect.y_offset < 0.0,
            "sibling below expanding subtree must be displaced upward, got {}",
            sibling_effect.y_offset
        );

        let rows = st.rows(&desc);
        let child_row = rows.iter().find(|r| r.row.id == 11).expect("child 11");
        let row_out = emit_tree_row_with_options(
            &desc,
            child_row,
            TreeRowIcon::None,
            TreeRowOptions::new()
                .with_opacity(child_effect.opacity)
                .with_clip_rect(child_effect.clip_rect),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        assert_eq!(row_out.clips.len(), 1);
        assert_eq!(row_out.primitives[0].clip_idx, 0);

        let mid_progress = st.subtree_transition(1).expect("active").height_progress();
        assert!(st.set_expanded(1, false, &[root(1), root(2)], children));
        let collapse = st.subtree_transition(1).expect("collapsing transition");
        assert!(!collapse.expanding);
        assert_eq!(collapse.collapsing_snapshot.len(), 2);
        assert!((collapse.height_progress() - mid_progress).abs() < 1e-4);
        assert_eq!(st.active_collapsing_rows(&desc).len(), 2);

        assert!(st.step_animations(0.20, normal));
        assert_eq!(st.active_subtree_transition_count(), 0);
        assert!(st.active_collapsing_rows(&desc).is_empty());
        assert!(!st.step_animations(0.016, normal));
    }

    #[test]
    fn subtree_collapse_snapshot_and_clip_height_respect_viewport_cap() {
        let mut st = TreeViewState::new(TREE_ROW);
        let roots = [root(1), root(2)];
        let kids = |id: u64| {
            if id == 1 {
                (100..2_100).map(|k| leaf(k, 1)).collect()
            } else {
                Vec::new()
            }
        };
        st.rebuild(&roots, kids);
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 180.0));
        let _ = st.rows(&desc);
        let visible_cap = desc.visible_capacity();

        assert!(st.set_expanded(1, true, &roots, kids));
        let expand = st.subtree_transition(1).expect("expand transition");
        let expected_cap = 180.0_f32.max(TREE_ROW * 6.0);
        assert!((expand.capped_height - expected_cap).abs() < 1e-3);
        assert!(expand.capped_height < expand.full_height);

        assert!(st.step_animations(0.25, MotionPolicy::normal()));
        assert_eq!(st.active_subtree_transition_count(), 0);
        assert!(st.set_expanded(1, false, &roots, kids));
        let collapse = st.subtree_transition(1).expect("collapse transition");
        assert!(
            collapse.collapsing_snapshot.len() <= visible_cap + 2,
            "snapshot {} exceeded visible_capacity + 2 ({})",
            collapse.collapsing_snapshot.len(),
            visible_cap + 2
        );
    }

    #[test]
    fn subtree_collapse_snapshot_preserves_metadata_after_clearing_row_tables() {
        let mut st = TreeViewState::new(TREE_ROW);
        let roots = [root(1), root(2)];
        st.rebuild(&roots, children);
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 240.0));
        let _ = st.rows(&desc);

        assert!(st.set_expanded(1, true, &roots, children));
        assert!(st.has_active_subtree_transitions());
        assert!(st.step_animations(0.25, MotionPolicy::normal()));
        assert!(!st.has_active_subtree_transitions());
        let rev_after_expand = st.subtree_transition_settle_revision();
        assert!(rev_after_expand >= 1);

        st.set_row_label(11, "Documents");
        st.set_row_label(12, "Pictures");
        st.set_row_icon(11, TreeRowIcon::fluent(FluentIcon::Folder));
        st.set_row_icon(12, TreeRowIcon::fluent(FluentIcon::Image));
        st.row_opacities.insert(11, 0.65);
        st.row_tint_fills.insert(12, Token::ACCENT);
        st.row_trailing_icons.insert(11, FluentIcon::Pin);

        assert!(st.set_expanded(1, false, &roots, children));
        assert!(st.has_active_subtree_transitions());
        st.clear_row_labels();
        st.row_icons.clear();
        st.row_opacities.clear();
        st.row_tint_fills.clear();
        st.row_trailing_icons.clear();

        let collapsing = st.active_collapsing_rows(&desc);
        assert_eq!(collapsing.len(), 2);
        assert_eq!(collapsing[0].row.id, 11);
        assert_eq!(collapsing[0].label.as_deref(), Some("Documents"));
        assert_eq!(collapsing[0].icon, TreeRowIcon::fluent(FluentIcon::Folder));
        assert!((collapsing[0].options.opacity - 0.65).abs() < 1e-4);
        assert_eq!(collapsing[0].options.trailing_icon, Some(FluentIcon::Pin));

        assert_eq!(collapsing[1].row.id, 12);
        assert_eq!(collapsing[1].label.as_deref(), Some("Pictures"));
        assert_eq!(collapsing[1].icon, TreeRowIcon::fluent(FluentIcon::Image));
        assert_eq!(collapsing[1].options.tint_fill, Some(Token::ACCENT));

        assert!(st.step_animations(0.25, MotionPolicy::normal()));
        assert!(!st.has_active_subtree_transitions());
        assert!(st.active_collapsing_rows(&desc).is_empty());
        assert!(st.subtree_transition_settle_revision() > rev_after_expand);
    }

    #[test]
    fn lazy_loading_delay_hysteresis_skeleton_injection_crossfade_and_cancel() {
        let normal = MotionPolicy::normal();
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 240.0));

        let mut fast = TreeViewState::new(TREE_ROW);
        let loading_roots = [
            TreeRow::new(1, 0, true).with_loaded(false).with_loading(true),
            root(2),
        ];
        let loaded_roots = [
            TreeRow::new(1, 0, true).with_loaded(true).with_loading(false),
            root(2),
        ];
        fast.rebuild(&loading_roots, |_| Vec::new());
        assert!(fast.set_expanded(1, true, &loading_roots, |_| Vec::new()));
        fast.snap_chevron_animations();
        assert_eq!(fast.active_loading_gate_count(), 1);
        assert_eq!(fast.next_discrete_wake_ms(), Some(250));
        assert!(!fast.has_active_animations(normal));
        assert!(!fast.step_animations(0.10, normal));
        assert!(fast.active_skeleton_rows(&desc).is_empty());

        fast.rebuild(&loaded_roots, children);
        assert_eq!(fast.active_loading_gate_count(), 0);
        assert!(fast.active_skeleton_rows(&desc).is_empty());

        let mut slow = TreeViewState::new(TREE_ROW);
        slow.rebuild(&loading_roots, |_| Vec::new());
        assert!(slow.set_expanded(1, true, &loading_roots, |_| Vec::new()));
        slow.snap_chevron_animations();
        assert!(slow.step_animations(0.25, normal));

        let skeletons = slow.active_skeleton_rows(&desc);
        assert_eq!(skeletons.len(), TREE_LOADING_SKELETON_ROWS);
        assert_eq!(slow.row_count(), 2, "skeleton rows must not pollute business order");
        for (i, sk) in skeletons.iter().enumerate() {
            assert_eq!(sk.depth, 1);
            assert!((sk.rect.size.y - TREE_ROW).abs() < f32::EPSILON);
            assert!((sk.width_ratio - TREE_LOADING_SKELETON_WIDTH_RATIOS[i]).abs() < 1e-5);
            assert!((sk.opacity - 1.0).abs() < 1e-5);
        }
        let sib_eff = slow.row_render_effect(&desc, 1);
        assert!((sib_eff.y_offset - 3.0 * TREE_ROW).abs() < 1e-3);

        assert!(slow.step_animations(0.05, normal));
        slow.rebuild(&loaded_roots, children);
        assert_eq!(slow.loading_gate(1).expect("gate").phase(), LoadingGatePhase::Visible);
        assert!((slow.row_render_effect(&desc, 1).opacity - 0.0).abs() < 1e-5);

        assert!(slow.step_animations(0.15, normal));
        assert_eq!(slow.loading_gate(1).expect("gate").phase(), LoadingGatePhase::Revealing);
        assert!(slow.step_animations(0.06, normal));
        let mid_child_op = slow.row_render_effect(&desc, 1).opacity;
        let mid_sk_op = slow.active_skeleton_rows(&desc)[0].opacity;
        assert!(mid_child_op > 0.0 && mid_child_op < 1.0);
        assert!(mid_sk_op > 0.0 && mid_sk_op < 1.0);

        assert!(slow.step_animations(0.08, normal));
        assert_eq!(slow.active_loading_gate_count(), 0);
        assert!(slow.active_skeleton_rows(&desc).is_empty());
        assert!(!slow.step_animations(0.016, normal));

        let mut cancel_pending = TreeViewState::new(TREE_ROW);
        cancel_pending.rebuild(&loading_roots, |_| Vec::new());
        assert!(cancel_pending.set_expanded(1, true, &loading_roots, |_| Vec::new()));
        assert_eq!(cancel_pending.active_loading_gate_count(), 1);
        assert!(cancel_pending.set_expanded(1, false, &loading_roots, |_| Vec::new()));
        assert_eq!(cancel_pending.active_loading_gate_count(), 0);
        assert_eq!(cancel_pending.next_discrete_wake_ms(), None);

        let mut cancel_visible = TreeViewState::new(TREE_ROW);
        cancel_visible.rebuild(&loading_roots, |_| Vec::new());
        assert!(cancel_visible.set_expanded(1, true, &loading_roots, |_| Vec::new()));
        assert!(cancel_visible.step_animations(0.30, normal));
        assert_eq!(cancel_visible.active_skeleton_rows(&desc).len(), 3);
        assert!(cancel_visible.set_expanded(1, false, &loading_roots, |_| Vec::new()));
        assert_eq!(cancel_visible.active_loading_gate_count(), 0);
        assert!(cancel_visible.active_skeleton_rows(&desc).is_empty());
    }

    #[test]
    fn tree_three_layer_orthogonal_motion_degradation() {
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 240.0));

        let mut no_movement = MotionPolicy::normal();
        no_movement.categories[MotionCategory::Movement.index()].enabled = false;
        let mut st = state();
        st.set_motion_policy(no_movement);
        assert!(st.set_expanded(1, true, &[root(1), root(2)], children));
        let tr = st.subtree_transition(1).expect("fade-only transition");
        assert!(tr.is_height_settled());
        assert!(st.row_render_effect(&desc, 1).clip_rect.is_none());
        assert!((st.row_render_effect(&desc, 1).y_offset).abs() < f32::EPSILON);
        assert!(st.step_animations(0.15, no_movement));
        assert_eq!(st.active_subtree_transition_count(), 0);
        assert!(st.set_expanded(1, false, &[root(1), root(2)], children));
        assert_eq!(
            st.active_subtree_transition_count(),
            0,
            "Movement disabled collapse must not allocate snapshot"
        );

        let mut no_deco = MotionPolicy::normal();
        no_deco.categories[MotionCategory::Decorative.index()].enabled = false;
        let loading_roots = [
            TreeRow::new(1, 0, true).with_loaded(false).with_loading(true),
            root(2),
        ];
        let mut sk_st = TreeViewState::new(TREE_ROW);
        sk_st.set_motion_policy(no_deco);
        sk_st.rebuild(&loading_roots, |_| Vec::new());
        assert!(sk_st.set_expanded(1, true, &loading_roots, |_| Vec::new()));
        sk_st.snap_chevron_animations();
        assert!(sk_st.step_animations(0.25, no_deco));
        assert!(!sk_st.has_active_animations(no_deco));
        assert!(!sk_st.step_animations(0.016, no_deco));
        let sk_rows = sk_st.active_skeleton_rows(&desc);
        assert_eq!(sk_rows.len(), 3);
        let sk_out = emit_tree_skeleton_row(
            &desc,
            sk_rows[0].rect,
            sk_rows[0].depth,
            sk_rows[0].width_ratio,
            sk_rows[0].opacity,
            Some(0.35),
            &sk_rows[0].skeleton_state,
            no_deco,
        );
        assert_eq!(sk_out.primitives.len(), 2);
        assert!(
            sk_out.payloads.is_empty(),
            "Decorative disabled skeleton must emit static solid blocks with zero shimmer payloads"
        );
    }

    #[test]
    fn tree_view_rows_preserves_upward_shifted_siblings_and_ov_clipping() {
        let normal = MotionPolicy::normal();
        let viewport_h = TREE_ROW * 6.0;
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, viewport_h));

        let mut no_div = TreeViewState::new(TREE_ROW);
        let roots = [root(1), root(2), root(3)];
        let children = |id: u64| -> Vec<TreeRow> {
            if id == 1 {
                (100..108).map(|cid| TreeRow::new(cid, 1, false)).collect()
            } else {
                Vec::new()
            }
        };
        no_div.rebuild(&roots, children);
        no_div.set_viewport_height(viewport_h);
        assert!(no_div.set_expanded(1, true, &roots, children));
        let visible_no_div = no_div.rows(&desc);
        assert!(
            visible_no_div.iter().any(|r| r.row.id == 2),
            "upward-shifted sibling row 2 must remain visible in viewport during early expand"
        );
        assert!(
            visible_no_div.iter().any(|r| r.row.id == 3),
            "upward-shifted sibling row 3 must remain visible in viewport during early expand"
        );

        let mut with_div = TreeViewState::new(TREE_ROW);
        let big_roots: Vec<TreeRow> = (1..=2000u64)
            .map(|id| TreeRow::new(id, 0, id == 1))
            .collect();
        with_div.set_row_divider_before(2, true);
        with_div.rebuild(&big_roots, children);
        with_div.set_viewport_height(viewport_h);
        assert!(with_div.set_expanded(1, true, &big_roots, children));
        let _ = with_div.step_animations(0.016, normal);
        let visible_with_div = with_div.rows(&desc);
        assert!(
            visible_with_div.len() <= desc.visible_capacity() + 12,
            "divider branch with active transition must stay O(V), got {} rows",
            visible_with_div.len()
        );
        assert!(
            visible_with_div.iter().any(|r| r.row.id == 2),
            "divider branch must preserve upward-shifted sibling row 2"
        );
    }

    #[test]
    fn reveal_node_expands_ancestors_and_consumes_pending_reveal_on_first_layout() {
        let roots = [TreeRow::new(1, 0, true)];
        let children = |id: u64| -> Vec<TreeRow> {
            if (1..20).contains(&id) {
                vec![TreeRow::new(id + 1, id as u16, id + 1 < 20)]
            } else {
                Vec::new()
            }
        };

        let mut state = TreeViewState::new_with_density(TreeViewDensity::Dense);
        state.rebuild(&roots, children);
        assert_eq!(state.row_count(), 1);
        assert_eq!(state.scroll_offset(), 0.0);

        assert!(state.reveal_node(
            20,
            &roots,
            children,
            TreeRevealOptions::instant(RevealAlign::Center),
        ));
        assert_eq!(state.row_count(), 20);
        assert!(state.has_pending_reveal());
        assert!(!state.is_animating());

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 220.0, TREE_ROW_DENSE * 5.0))
            .with_density(TreeViewDensity::Dense);
        let visible = state.rows(&desc);
        assert!(!state.has_pending_reveal());
        assert!(
            state.scroll_offset() > 0.0,
            "pending_reveal should scroll down to deep target row"
        );
        assert!(
            visible.iter().any(|r| r.row.id == 20),
            "target row 20 must be visible after pending_reveal consumption"
        );

        assert!(state.reveal_node(
            10,
            &roots,
            children,
            TreeRevealOptions::smooth(RevealAlign::Top),
        ));
        assert!(state.scroll.is_animating());
    }

    #[test]
    fn navigation_page_keys_and_search_match_auto_reveal() {
        let roots: Vec<TreeRow> = (1..=40u64).map(|id| TreeRow::new(id, 0, false)).collect();
        let children = |_id: u64| Vec::new();
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, TREE_ROW * 4.0));

        let mut state = TreeViewState::new(TREE_ROW);
        for id in 1..=40u64 {
            state.set_row_label(id, format!("Item {id}"));
        }
        state.rebuild(&roots, children);
        let _ = state.rows(&desc);
        assert_eq!(state.scroll_offset(), 0.0);

        let pg_down = unbound_input::KeyChord::named("PageDown");
        assert!(state.handle_key(&pg_down, &roots, children));
        assert!(state.handle_key(&pg_down, &roots, children));
        assert!(
            state.scroll_offset() > 0.0,
            "PageDown must advance focus and scroll viewport"
        );

        let before_up = state.scroll_offset();
        let pg_up = unbound_input::KeyChord::named("PageUp");
        assert!(state.handle_key(&pg_up, &roots, children));
        assert!(state.scroll_offset() <= before_up);

        state
            .search_filter_mut()
            .set_mode(TreeFilterMode::HighlightJump);
        let _ = state.apply_search_filter("Item 38", &roots, children);
        assert_eq!(state.next_search_match(), Some(38));
        assert_eq!(state.focused, Some(38));
        assert!(
            state.scroll_offset() > TREE_ROW * 20.0,
            "HighlightJump match should auto-reveal row 38"
        );
    }

    #[test]
    fn horizontal_scroll_no_depth_truncation_scrollbar_guides_and_reveal_margin() {
        let roots = [TreeRow::new(1, 0, true)];
        let children = |id: u64| -> Vec<TreeRow> {
            if (1..=18).contains(&id) {
                vec![TreeRow::new(id + 1, id as u16, id < 18)]
            } else {
                Vec::new()
            }
        };

        let mut state = TreeViewState::new_with_density(TreeViewDensity::Dense);
        for id in 1..=19u64 {
            state.set_row_label(id, format!("DeepNode_{id}_LongIdentifier"));
        }
        state.expand_all(&roots, children);
        assert!(!state.is_animating());

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 200.0, TREE_ROW_DENSE * 8.0))
            .with_density(TreeViewDensity::Dense)
            .with_horizontal_scroll(true);

        let x12 = tree_row_label_x(&desc, 12, false);
        let x18 = tree_row_label_x(&desc, 18, false);
        assert!((x18 - x12 - 6.0 * desc.indent).abs() < 1e-3);

        let _ = state.rows(&desc);
        assert!(
            state.content_width_for_desc(&desc) > desc.rect.size.x,
            "deep tree content width must exceed narrow viewport"
        );
        let h_bar_out = emit_tree_horizontal_scrollbar(9001, &desc, &state, ControlState::default());
        assert!(
            !h_bar_out.output.primitives.is_empty(),
            "overflowing horizontal_scroll must emit horizontal scrollbar"
        );

        assert!(state.reveal_node(
            19,
            &roots,
            children,
            TreeRevealOptions::instant(RevealAlign::Nearest),
        ));
        let expected_left = (18.0 * desc.indent + 14.0 - TREE_REVEAL_HORIZONTAL_MARGIN).max(0.0);
        assert!(
            (state.scroll_offset_x() - expected_left).abs() <= 1.0,
            "horizontal reveal should leave ~16px margin before chevron: got {}, expected {}",
            state.scroll_offset_x(),
            expected_left
        );

        let visible = state.rows(&desc);
        let target_row = visible
            .iter()
            .copied()
            .find(|r| r.row.id == 19)
            .expect("row 19 should be visible");
        let opts_unscrolled = TreeRowOptions::new().with_scroll_x(0.0);
        let opts_scrolled = state.row_options(19);
        assert!(opts_scrolled.scroll_x > 0.0);
        let out_unscrolled = emit_tree_row_with_options(
            &desc,
            &target_row,
            TreeRowIcon::None,
            opts_unscrolled,
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        let out_scrolled = emit_tree_row_with_options(
            &desc,
            &target_row,
            TreeRowIcon::None,
            opts_scrolled,
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );
        let guides_unscrolled: Vec<f32> = out_unscrolled
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Line)
            .map(|p| p.local_pos[0])
            .collect();
        let guides_scrolled: Vec<f32> = out_scrolled
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Line)
            .map(|p| p.local_pos[0])
            .collect();
        assert!(
            guides_scrolled.len() < guides_unscrolled.len(),
            "scrolled-out indent guides should be clipped"
        );
        assert!(
            guides_scrolled
                .iter()
                .all(|&x| x >= target_row.rect.origin.x && x <= target_row.rect.max().x),
            "remaining indent guides must stay within row viewport"
        );
    }

    #[test]
    fn batch_expand_collapse_and_depth_apis_are_accurate_with_zero_idle_animation() {
        let roots = [TreeRow::new(1, 0, true), TreeRow::new(2, 0, true)];
        let children = |id: u64| -> Vec<TreeRow> {
            match id {
                1 => vec![TreeRow::new(11, 1, true), TreeRow::new(12, 1, true)],
                11 => vec![TreeRow::new(111, 2, true)],
                111 => vec![TreeRow::new(1111, 3, false)],
                12 => vec![TreeRow::new(121, 2, false)],
                2 => vec![TreeRow::new(21, 1, false)],
                _ => Vec::new(),
            }
        };

        let mut state = TreeViewState::new(TREE_ROW);
        state.rebuild(&roots, children);
        assert_eq!(state.max_depth(&roots, children), 3);

        assert!(state.expand_all(&roots, children) > 0);
        assert_eq!(state.row_count(), 8);
        assert!(!state.is_animating());

        assert!(state.collapse_all(&roots, children) > 0);
        assert_eq!(state.row_count(), 2);
        assert!(!state.is_animating());

        assert_eq!(state.expand_siblings(1, &roots, children), 2);
        assert!(state.tree.is_expanded(1));
        assert!(state.tree.is_expanded(2));
        assert!(!state.is_animating());

        assert_eq!(state.collapse_siblings(1, &roots, children), 2);
        assert!(!state.tree.is_expanded(1));
        assert!(!state.tree.is_expanded(2));
        assert!(!state.is_animating());

        assert!(state.expand_subtree(1, &roots, children) > 0);
        assert!(state.tree.is_expanded(111));
        assert!(!state.tree.is_expanded(2));
        assert!(!state.is_animating());

        assert_eq!(state.collapse_subtree(11, &roots, children), 2);
        assert!(!state.tree.is_expanded(11));
        assert!(!state.tree.is_expanded(111));
        assert!(state.tree.is_expanded(1));
        assert!(state.tree.is_expanded(12));
        assert!(!state.is_animating());

        let _ = state.expand_to_depth(2, &roots, children);
        assert!(state.row(111).is_some());
        assert!(state.row(1111).is_none());
        assert!(!state.is_animating());

        let _ = state.expand_subtree_to_depth(11, 2, &roots, children);
        assert!(state.row(1111).is_some());
        assert!(!state.is_animating());
    }

    #[test]
    fn dense_density_row_extension_slots_and_adr_0024_standard_zero_regression() {
        assert_eq!(TreeViewDensity::Dense.row_height(), TREE_ROW_DENSE);
        assert_eq!(TreeViewDensity::Dense.font_size(), TREE_FONT_SIZE_DENSE);
        assert_eq!(TreeViewDensity::Standard.row_height(), TREE_ROW);
        assert_eq!(TreeViewDensity::Standard.font_size(), TREE_FONT_SIZE);

        let std_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 280.0, TREE_ROW * 4.0));
        assert!(!std_desc.horizontal_scroll);
        assert_eq!(std_desc.density, TreeViewDensity::Standard);
        assert_eq!(std_desc.row_height, TREE_ROW);
        let std_row = TreeViewRow {
            row: TreeRow::new(1, 0, true),
            item: 0,
            rect: Rect::new(0.0, 0.0, 280.0, TREE_ROW),
        };
        let std_state = TreeViewState::new(TREE_ROW);
        let h_out_disabled =
            emit_tree_horizontal_scrollbar(9002, &std_desc, &std_state, ControlState::default());
        assert!(h_out_disabled.output.primitives.is_empty());

        let base_out = emit_tree_row_with_options(
            &std_desc,
            &std_row,
            TreeRowIcon::None,
            TreeRowOptions::new(),
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
        );

        let dense_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 280.0, TREE_ROW_DENSE * 4.0))
            .with_density(TreeViewDensity::Dense);
        let dense_row = TreeViewRow {
            row: TreeRow::new(2, 1, false),
            item: 0,
            rect: Rect::new(0.0, 0.0, 280.0, TREE_ROW_DENSE),
        };
        let opts = TreeRowOptions::new()
            .with_trailing_badge(Some(TreeRowBadge::new("2p", Token::TEXT_PRIMARY, Token::HOVER)))
            .with_status_dots(vec![
                TreeRowStatusDot::new(Token::WARNING),
                TreeRowStatusDot::new(Token::ERROR),
            ])
            .with_secondary_text(Some("1.4ms"), Some(Token::TEXT_SECONDARY))
            .with_label_spans(vec![
                TreeRowLabelSpan::new("<Grid>", Token::PRIMARY),
                TreeRowLabelSpan::new(" #root", Token::TEXT_SECONDARY),
            ]);
        let mut shaped_texts = Vec::new();
        let ext_out = emit_tree_row_with_options_and_shaper(
            &dense_desc,
            &dense_row,
            TreeRowIcon::None,
            opts,
            false,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
            |text, pos, size| {
                shaped_texts.push((text.to_owned(), pos, size));
                vec![GlyphQuad {
                    rect: Rect::new(pos.x, pos.y, text.len() as f32 * 6.0, size),
                    uv: [0.0, 0.0, 1.0, 1.0],
                    layer: 0,
                    msdf: false,
                    color: false,
                    phase: 0,
                }]
            },
        );
        assert!(ext_out.primitives.len() > base_out.primitives.len());
        assert!(shaped_texts.iter().any(|(t, _, _)| t == "<Grid>"));
        assert!(shaped_texts.iter().any(|(t, _, _)| t == " #root"));
        assert!(shaped_texts.iter().any(|(t, _, _)| t == "2p"));
        assert!(shaped_texts.iter().any(|(t, _, _)| t == "1.4ms"));
        assert_eq!(
            ext_out.a11y.as_ref().map(|a| a.label.as_str()),
            Some("<Grid> #root")
        );
    }

    #[test]
    fn context_menu_builder_supports_bilingual_callback_and_dynamic_depth_submenu() {
        let items_shallow = build_tree_context_menu_items(
            TreeContextMenuContext {
                has_children: true,
                is_expanded: false,
                has_expandable_siblings: true,
                max_depth: 4,
            },
            default_tree_context_menu_label,
        );
        let depth_sub = items_shallow
            .iter()
            .find(|i| {
                i.id.as_ref().map(crate::menu::MenuItemId::as_str)
                    == Some(TREE_CONTEXT_MENU_EXPAND_DEPTH_SUBMENU_ID)
            })
            .expect("depth submenu must exist");
        assert!(depth_sub.has_submenu());
        let shallow_children = depth_sub.submenu.as_deref().expect("submenu items");
        assert_eq!(shallow_children.len(), 4);
        assert_eq!(
            shallow_children[3]
                .id
                .as_ref()
                .and_then(|id| TreeViewContextAction::from_menu_id(id.as_str())),
            Some(TreeViewContextAction::ExpandToDepth(4))
        );

        let items_deep = build_tree_context_menu_items(
            TreeContextMenuContext {
                has_children: true,
                is_expanded: true,
                has_expandable_siblings: false,
                max_depth: 16,
            },
            |label| match label {
                TreeContextMenuLabel::CollapseNode => "L10N_COLLAPSE".to_owned(),
                TreeContextMenuLabel::DepthLevel {
                    depth,
                    is_deepest_overflow: true,
                } => format!("L10N_DEEPEST_{depth}"),
                other => default_tree_context_menu_label(other),
            },
        );
        assert_eq!(items_deep[0].label, "L10N_COLLAPSE");
        assert_eq!(
            items_deep[0]
                .id
                .as_ref()
                .and_then(|id| TreeViewContextAction::from_menu_id(id.as_str())),
            Some(TreeViewContextAction::CollapseNode)
        );
        let deep_sub = items_deep
            .iter()
            .find(|i| {
                i.id.as_ref().map(crate::menu::MenuItemId::as_str)
                    == Some(TREE_CONTEXT_MENU_EXPAND_DEPTH_SUBMENU_ID)
            })
            .expect("deep submenu must exist");
        let deep_children = deep_sub.submenu.as_deref().expect("deep submenu items");
        assert_eq!(deep_children.len(), 12);
        let last = deep_children.last().expect("deepest item");
        assert_eq!(last.label, "L10N_DEEPEST_16");
        assert_eq!(
            last.id
                .as_ref()
                .and_then(|id| TreeViewContextAction::from_menu_id(id.as_str())),
            Some(TreeViewContextAction::ExpandToDepth(16))
        );
    }

    #[test]
    fn indent_policy_linear_default_zero_regression_and_capped_compressed_curve_with_depth_badge() {
        assert_eq!(TreeIndentPolicy::default(), TreeIndentPolicy::Linear);
        let linear_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, TREE_ROW * 6.0));
        assert_eq!(linear_desc.indent_policy, TreeIndentPolicy::Linear);
        assert!((linear_desc.indent_for_depth(0) - 0.0).abs() < 1e-4);
        assert!((linear_desc.indent_for_depth(20) - 20.0 * TREE_INDENT).abs() < 1e-4);
        assert!(tree_row_depth_badge_rect(&linear_desc, linear_desc.rect, 20, 0.0).is_none());

        let capped_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, TREE_ROW * 6.0))
            .with_indent_policy(TreeIndentPolicy::CappedCompressed);

        for depth in 0..=6u16 {
            let expected = f32::from(depth) * TREE_INDENT;
            assert!(
                (capped_desc.indent_for_depth(depth) - expected).abs() < 1e-4,
                "depth {depth} should be linear {expected}, got {}",
                capped_desc.indent_for_depth(depth)
            );
            assert!(
                tree_row_depth_badge_rect(&capped_desc, capped_desc.rect, depth, 0.0).is_none()
            );
        }

        let mut prev = capped_desc.indent_for_depth(6);
        let mut prev_step = TREE_INDENT;
        for depth in 7..=14u16 {
            let cur = capped_desc.indent_for_depth(depth);
            let step = cur - prev;
            assert!(step > 0.0, "depth {depth} must increase monotonically");
            assert!(
                step < TREE_INDENT,
                "depth {depth} step ({step}) must decay below linear indent"
            );
            assert!(
                step <= prev_step + 1e-4,
                "depth {depth} step ({step}) must be non-increasing vs prev ({prev_step})"
            );
            assert!(
                tree_row_depth_badge_rect(&capped_desc, capped_desc.rect, depth, 0.0).is_none()
            );
            prev = cur;
            prev_step = step;
        }

        let cap = capped_desc.indent_for_depth(14);
        assert!(
            (144.0..=160.0).contains(&cap),
            "capped indent {cap} must be in 144..=160px"
        );
        for depth in [15u16, 24, 128, 16_380, u16::MAX] {
            assert!(
                (capped_desc.indent_for_depth(depth) - cap).abs() < 1e-4,
                "depth {depth} must stay capped at {cap}"
            );
            assert!(
                tree_row_depth_badge_rect(&capped_desc, capped_desc.rect, depth, 0.0).is_some(),
                "depth {depth} must expose a depth badge rect"
            );
            assert_eq!(
                capped_desc.indent_policy.depth_badge_text(depth).as_deref(),
                Some(format!("L{depth}").as_str())
            );
        }

        for depth in [15u16, 16_380] {
            let row = TreeViewRow {
                row: TreeRow::new(u64::from(depth), depth, true),
                item: 0,
                rect: Rect::new(0.0, 0.0, 260.0, TREE_ROW),
            };
            let mut shaped_texts = Vec::new();
            let out = emit_tree_row_with_options_and_shaper(
                &capped_desc,
                &row,
                TreeRowIcon::None,
                TreeRowOptions::new(),
                false,
                ControlState::default(),
                &[],
                TreeViewTokens::standard(),
                |text, _origin, _size| {
                    shaped_texts.push(text.to_owned());
                    Vec::new()
                },
            );
            assert!(
                shaped_texts.iter().any(|t| t == &format!("L{depth}")),
                "expected depth badge text L{depth}, shaped={shaped_texts:?}"
            );
            assert!(
                out.primitives.len() >= 4,
                "depth badge pill surface should be emitted"
            );
        }
    }

    #[test]
    fn extreme_depth_o1_allocation_guide_clipping_and_bounded_content_width() {
        for depth in [16_380u16, u16::MAX] {
            for policy in [TreeIndentPolicy::Linear, TreeIndentPolicy::CappedCompressed] {
                for guides in [false, true] {
                    let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, TREE_ROW * 4.0))
                        .with_indent_policy(policy)
                        .with_indent_guides(guides)
                        .with_horizontal_scroll(true);
                    let row = TreeViewRow {
                        row: TreeRow::new(1, depth, true),
                        item: 0,
                        rect: Rect::new(0.0, 0.0, 240.0, TREE_ROW),
                    };
                    let out = emit_tree_row_with_options(
                        &desc,
                        &row,
                        TreeRowIcon::None,
                        TreeRowOptions::new(),
                        false,
                        ControlState::default(),
                        &[],
                        TreeViewTokens::standard(),
                    );
                    assert!(
                        out.primitives.capacity() <= 256,
                        "O(1) allocation violated for depth={depth} policy={policy:?} guides={guides}: cap={}",
                        out.primitives.capacity()
                    );
                    assert!(
                        out.primitives.len() <= 256,
                        "O(1) primitive count violated for depth={depth} policy={policy:?} guides={guides}: len={}",
                        out.primitives.len()
                    );
                    let guide_xs: Vec<f32> = out
                        .primitives
                        .iter()
                        .filter(|p| p.prim_type() == PrimType::Line)
                        .map(|p| p.local_pos[0])
                        .collect();
                    if !guides {
                        assert!(guide_xs.is_empty());
                    } else {
                        assert!(
                            guide_xs
                                .iter()
                                .all(|&x| x >= row.rect.origin.x && x <= row.rect.max().x),
                            "all emitted indent guides must be clipped to row viewport"
                        );
                    }
                }
            }

            let roots = [TreeRow::new(1, depth, false)];
            let mut state = TreeViewState::new(TREE_ROW);
            state.set_row_label(1, "ExtremeDepthLeaf");
            state.rebuild(&roots, |_| Vec::new());

            let capped_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, TREE_ROW * 4.0))
                .with_indent_policy(TreeIndentPolicy::CappedCompressed)
                .with_horizontal_scroll(true);
            let capped_w = state.content_width_for_desc(&capped_desc);
            assert!(
                capped_w.is_finite() && capped_w < 1_000.0,
                "capped content_width_for_desc at depth {depth} must stay bounded, got {capped_w}"
            );
        }
    }

    #[test]
    fn cjk_fullwidth_row_width_estimation_and_explicit_width_precedence() {
        let roots = [TreeRow::new(1, 0, false)];
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 120.0, TREE_ROW * 4.0))
            .with_horizontal_scroll(true);

        let ascii_16 = "abcdefghijklmnop";
        let cjk_16 = "\u{6587}\u{6863}\u{76EE}\u{5F55}\u{6811}\u{5F62}\u{89C6}\u{56FE}\u{6D4B}\u{8BD5}\u{5168}\u{89D2}\u{5B57}\u{7B26}\u{5BBD}\u{5EA6}";
        assert_eq!(ascii_16.chars().count(), 16);
        assert_eq!(cjk_16.chars().count(), 16);

        let mut ascii_state = TreeViewState::new(TREE_ROW);
        ascii_state.set_row_label(1, ascii_16);
        ascii_state.rebuild(&roots, |_| Vec::new());

        let mut cjk_state = TreeViewState::new(TREE_ROW);
        cjk_state.set_row_label(1, cjk_16);
        cjk_state.rebuild(&roots, |_| Vec::new());

        let ascii_w = ascii_state.content_width_for_desc(&desc);
        let cjk_w = cjk_state.content_width_for_desc(&desc);
        let expected_delta = 16.0 * TREE_FONT_SIZE * (1.0 - 0.58);
        assert!(
            cjk_w > ascii_w + expected_delta * 0.9,
            "CJK label width ({cjk_w}) should exceed ASCII ({ascii_w}) by ~{expected_delta}"
        );

        let mut span_ascii = TreeViewState::new(TREE_ROW);
        span_ascii.set_row_label_spans(1, vec![TreeRowLabelSpan::new(ascii_16, Token::TEXT_PRIMARY)]);
        span_ascii.set_row_trailing_badge(
            1,
            Some(TreeRowBadge::new("abcd", Token::TEXT_PRIMARY, Token::HOVER)),
        );
        span_ascii.set_row_secondary_text(1, Some("123456"), None);
        span_ascii.rebuild(&roots, |_| Vec::new());

        let mut span_cjk = TreeViewState::new(TREE_ROW);
        span_cjk.set_row_label_spans(1, vec![TreeRowLabelSpan::new(cjk_16, Token::TEXT_PRIMARY)]);
        span_cjk.set_row_trailing_badge(
            1,
            Some(TreeRowBadge::new(
                "\u{5DF2}\u{5B8C}\u{6210}\u{9879}",
                Token::TEXT_PRIMARY,
                Token::HOVER,
            )),
        );
        span_cjk.set_row_secondary_text(
            1,
            Some("\u{6B21}\u{7EA7}\u{8BF4}\u{660E}\u{6587}\u{672C}"),
            None,
        );
        span_cjk.rebuild(&roots, |_| Vec::new());

        assert!(
            span_cjk.content_width_for_desc(&desc) > span_ascii.content_width_for_desc(&desc) + 80.0,
            "CJK spans + badge + secondary text must estimate significantly wider than ASCII"
        );

        cjk_state.set_row_width(1, 512.0);
        assert!(
            (cjk_state.content_width_for_desc(&desc) - 512.0).abs() < 1e-3,
            "explicit set_row_width must take precedence over estimation"
        );
    }

    #[test]
    fn ensure_row_horizontally_visible_noop_minimal_shift_and_clamping() {
        let roots = [TreeRow::new(1, 0, true)];
        let children = |id: u64| -> Vec<TreeRow> {
            match id {
                1 => vec![TreeRow::new(2, 6, true)],
                2 => vec![TreeRow::new(3, 14, false)],
                _ => Vec::new(),
            }
        };
        let mut state = TreeViewState::new(TREE_ROW);
        state.set_row_label(1, "Root");
        state.set_row_label(2, "MidNode");
        state.set_row_label(3, "DeepLeafNodeName");
        state.expand_all(&roots, children);

        let disabled_desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 220.0, TREE_ROW * 4.0));
        assert!(!state.ensure_row_horizontally_visible(
            &disabled_desc,
            3,
            ScrollBehavior::Instant,
        ));
        assert!((state.scroll_offset_x() - 0.0).abs() < 1e-4);

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 220.0, TREE_ROW * 4.0))
            .with_horizontal_scroll(true);
        let _ = state.rows(&desc);
        assert!(!state.ensure_row_horizontally_visible(&desc, 1, ScrollBehavior::Instant));
        assert!((state.scroll_offset_x() - 0.0).abs() < 1e-4);

        state.set_row_width(2, 260.0);
        state.set_row_width(3, 480.0);
        assert!(state.ensure_row_horizontally_visible(&desc, 2, ScrollBehavior::Instant));
        assert!(
            (state.scroll_offset_x() - 40.0).abs() < 1e-3,
            "expected minimal right shift 40.0, got {}",
            state.scroll_offset_x()
        );
        assert!(!state.ensure_row_horizontally_visible(&desc, 2, ScrollBehavior::Instant));

        assert!(state.ensure_row_horizontally_visible(&desc, 3, ScrollBehavior::Instant));
        let max_scroll_x = (state.content_width_for_desc(&desc) - desc.rect.size.x).max(0.0);
        assert!(
            state.scroll_offset_x() <= max_scroll_x + 1e-3 && state.scroll_offset_x() > 40.0,
            "offset {} must be clamped within (40.0, {max_scroll_x}]",
            state.scroll_offset_x()
        );

        assert!(state.ensure_row_horizontally_visible(&desc, 1, ScrollBehavior::Smooth));
        assert!(state.scroll.is_animating());
        assert!(state.ensure_row_horizontally_visible(&desc, 1, ScrollBehavior::Instant));
        assert!((state.scroll_offset_x() - 0.0).abs() < 1e-4);

        let mut nan_desc = desc.clone();
        nan_desc.rect.size.x = f32::NAN;
        assert!(!state.ensure_row_horizontally_visible(&nan_desc, 2, ScrollBehavior::Instant));
        assert!((state.scroll_offset_x() - 0.0).abs() < 1e-4);
        nan_desc.rect.size.x = f32::INFINITY;
        assert!(!state.ensure_row_horizontally_visible(&nan_desc, 2, ScrollBehavior::Instant));

        assert!(!state.is_row_label_truncated(1));
        state.set_row_label_truncated(1, true);
        assert!(state.is_row_label_truncated(1));
        state.replace_truncated_row_labels([2, 3]);
        assert!(!state.is_row_label_truncated(1));
        assert!(state.is_row_label_truncated(2));
        assert!(state.is_row_label_truncated(3));
        state.clear_truncated_row_labels();
        assert!(!state.is_row_label_truncated(2));
    }

    #[test]
    fn tree_view_allow_reorder_defaults_false_and_noops() {
        let roots = [root(1), root(2), root(3)];
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, TREE_ROW * 4.0));
        assert!(!desc.allow_reorder);

        let mut st = TreeViewState::new(TREE_ROW);
        st.rebuild(&roots, children);
        st.focused = Some(1);
        assert!(!st.is_reordering());
        assert!(!st.is_persisted_reorder_dirty());
        assert!(!st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 12.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(!st.handle_reorder_command(
            &desc,
            unbound_input::commands::builtin_commands::REORDER_MOVE_DOWN,
            &roots,
            children,
        ));
        assert!(!st.is_reordering());
        assert!(!st.is_persisted_reorder_dirty());
        assert_eq!(st.projected_root_ids(&roots), vec![1, 2, 3]);
    }

    #[test]
    fn tree_view_top_level_drag_reorder_threshold_insertion_line_and_esc_cancel() {
        let roots = [root(1), root(2), root(3)];
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, TREE_ROW * 4.0))
            .with_allow_reorder(true);
        let mut st = TreeViewState::new(TREE_ROW);
        st.rebuild(&roots, children);

        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(40.0, 18.0),
                delta: Vec2::new(0.0, 2.0),
            },
            1_060,
        ));
        assert!(!st.is_reordering());
        assert!(!st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(40.0, 18.0),
                button: PointerButton::Left,
            },
            1_120,
        ));
        assert_eq!(st.projected_root_ids(&roots), vec![1, 2, 3]);
        assert!(!st.is_persisted_reorder_dirty());

        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            2_000,
        ));
        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(40.0, TREE_ROW * 2.5),
                delta: Vec2::new(0.0, TREE_ROW * 2.5 - 16.0),
            },
            2_060,
        ));
        assert!(st.is_reordering());
        assert!(!st.is_persisted_reorder_dirty());
        let bg_out =
            emit_tree_background_with_state(1, &desc, &st, TreeViewTokens::standard(), false);
        assert!(bg_out.primitives.iter().any(|p| {
            (p.size[1] - REORDER_INSERTION_LINE_THICKNESS_DP).abs() < 0.01
                && (p.fill_token_or_uv as u16) == Token::PRIMARY.raw()
        }));

        let esc = unbound_input::KeyChord::new(unbound_input::KeyName::Named("Escape"));
        assert!(st.handle_key(&esc, &roots, children));
        assert!(!st.is_reordering());
        assert!(!st.is_persisted_reorder_dirty());
        assert_eq!(st.projected_root_ids(&roots), vec![1, 2, 3]);

        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            3_000,
        ));
        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(40.0, TREE_ROW * 2.8),
                delta: Vec2::new(0.0, TREE_ROW * 2.8 - 16.0),
            },
            3_060,
        ));
        assert!(st.is_reordering());
        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(40.0, TREE_ROW * 2.8),
                button: PointerButton::Left,
            },
            3_200,
        ));
        assert!(!st.is_reordering());
        assert!(st.take_persisted_reorder_dirty());
        assert_eq!(st.persisted_reorder_revision(), 1);
        assert_eq!(st.projected_root_ids(&roots), vec![2, 3, 1]);
        assert!(st.drain_events().iter().any(|ev| matches!(
            ev,
            TreeViewEvent::Reordered {
                occurrence_key: 1,
                from_index: 0,
                to_index: 2,
            }
        )));
    }

    #[test]
    fn tree_view_reorder_ignores_children_and_preserves_drop_into_folder() {
        let roots = [root(1), root(2)];
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, TREE_ROW * 6.0))
            .with_allow_reorder(true);
        let mut st = TreeViewState::new(TREE_ROW);
        st.tree.set_expanded(1, true);
        st.rebuild(&roots, children);
        assert_eq!(st.visible_order().iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 11, 12, 2]);

        assert!(!st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, TREE_ROW + 12.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(!st.is_reordering());

        st.focused = Some(11);
        assert!(!st.handle_reorder_command(
            &desc,
            unbound_input::commands::builtin_commands::REORDER_MOVE_DOWN,
            &roots,
            children,
        ));

        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, TREE_ROW * 3.0 + 12.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            2_000,
        ));
        assert!(st.handle_reorder_pointer_event(
            &desc,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(40.0, TREE_ROW + 12.0),
                delta: Vec2::new(0.0, -TREE_ROW * 2.0),
            },
            2_060,
        ));
        assert!(st.is_reordering());
        assert_eq!(st.reorder_drop_target(), None);
        assert!(st.cancel_reorder_drag());

        assert_eq!(
            st.drop_target_at(&desc, Vec2::new(40.0, TREE_ROW + 12.0)),
            Some(11)
        );
        let phase = st.begin_node_drag_press(11, None, Vec2::new(40.0, TREE_ROW + 12.0), 3_000, 1);
        assert_eq!(phase, DragGuardPhase::Pending);
        let _ = st.cancel_node_drag(None);
    }

    #[test]
    fn tree_view_keyboard_reorder_and_hydrate_export_reset_roundtrip() {
        let roots = [root(10), root(20), root(30), root(40)];
        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, TREE_ROW * 5.0))
            .with_allow_reorder(true);
        let mut st = TreeViewState::new(TREE_ROW);
        st.rebuild(&roots, |_| Vec::new());
        st.focused = Some(20);

        assert!(st.handle_reorder_command(
            &desc,
            unbound_input::commands::builtin_commands::REORDER_MOVE_UP,
            &roots,
            |_| Vec::new(),
        ));
        assert_eq!(st.projected_root_ids(&roots), vec![20, 10, 30, 40]);
        assert_eq!(st.focused, Some(20));
        assert!(st.take_persisted_reorder_dirty());

        assert!(st.handle_reorder_command(
            &desc,
            unbound_input::commands::builtin_commands::REORDER_MOVE_BOTTOM,
            &roots,
            |_| Vec::new(),
        ));
        assert_eq!(st.projected_root_ids(&roots), vec![10, 30, 40, 20]);
        assert_eq!(st.focused, Some(20));
        assert!(st.take_persisted_reorder_dirty());

        let exported = st.export_reorder_layout(&roots).expect("exported overlay");
        let mut restored = TreeViewState::new(TREE_ROW);
        assert!(restored.hydrate_reorder_layout(&exported));
        assert!(!restored.is_persisted_reorder_dirty());
        assert_eq!(restored.persisted_reorder_revision(), 0);
        restored.rebuild(&roots, |_| Vec::new());
        assert_eq!(restored.projected_root_ids(&roots), vec![10, 30, 40, 20]);
        assert_eq!(
            restored.visible_order().iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![10, 30, 40, 20]
        );

        assert!(restored.reset_reorder_layout());
        assert!(restored.take_persisted_reorder_dirty());
        assert_eq!(restored.persisted_reorder_revision(), 1);
        restored.rebuild(&roots, |_| Vec::new());
        assert_eq!(restored.projected_root_ids(&roots), vec![10, 20, 30, 40]);
        assert_eq!(restored.export_reorder_layout(&roots), None);
    }

    #[test]
    fn tree_view_multi_select_supports_single_ctrl_toggle_and_shift_range() {
        let roots = vec![
            TreeRow::new(1, 0, false),
            TreeRow::new(2, 0, false),
            TreeRow::new(3, 0, false),
            TreeRow::new(4, 0, false),
            TreeRow::new(5, 0, false),
        ];
        let mut st = TreeViewState::new(TREE_ROW);
        st.rebuild(&roots, |_| Vec::new());

        assert!(st.select_with_modifiers(2, TreeSelectionModifiers::NONE));
        assert_eq!(st.selected_ids_ordered(), vec![2]);
        assert_eq!(st.selection_anchor(), Some(2));

        assert!(st.select_with_modifiers(4, TreeSelectionModifiers::SHIFT));
        assert_eq!(st.selected_ids_ordered(), vec![2, 3, 4]);
        assert_eq!(st.selection_anchor(), Some(2));

        assert!(st.select_with_modifiers(1, TreeSelectionModifiers::SHIFT));
        assert_eq!(st.selected_ids_ordered(), vec![1, 2]);
        assert_eq!(st.selection_anchor(), Some(2));

        assert!(st.select_with_modifiers(5, TreeSelectionModifiers::CTRL));
        assert_eq!(st.selected_ids_ordered(), vec![1, 2, 5]);
        assert_eq!(st.selection_anchor(), Some(5));

        assert!(st.select_with_modifiers(2, TreeSelectionModifiers::CTRL));
        assert_eq!(st.selected_ids_ordered(), vec![1, 5]);

        assert!(st.select_with_modifiers(3, TreeSelectionModifiers::CTRL_SHIFT));
        assert_eq!(st.selected_ids_ordered(), vec![1, 2, 3, 5]);

        let events = st.drain_events();
        assert!(events.iter().any(|e| {
            matches!(
                e,
                TreeViewEvent::SelectionChanged { selected } if selected == &vec![1, 2, 3, 5]
            )
        }));
    }

    #[test]
    fn tree_view_trailing_action_icons_do_not_trigger_expand_collapse_or_rename() {
        let roots = vec![TreeRow::new(10, 0, true), TreeRow::new(20, 0, false)];
        let children = |id: u64| {
            if id == 10 {
                vec![TreeRow::new(11, 1, false)]
            } else {
                Vec::new()
            }
        };

        let mut st = TreeViewState::new(TREE_ROW);
        st.set_expanded(10, true, &roots, children);
        st.select_with_modifiers(10, TreeSelectionModifiers::NONE);
        let actions = vec![
            TreeRowAction::new(1, FluentIcon::Eye, "Toggle visibility").with_active(true),
            TreeRowAction::new(2, FluentIcon::Lock, "Toggle lock"),
        ];
        st.set_row_trailing_actions(10, actions.clone());
        let _ = st.drain_events();

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 320.0, 200.0));
        let rows = st.rows(&desc);
        let row10 = rows.iter().find(|r| r.row.id == 10).expect("row 10");
        let opts = TreeRowOptions::new()
            .with_label("Player")
            .with_trailing_actions(actions);
        let out = emit_tree_row_with_options_and_shaper(
            &desc,
            row10,
            TreeRowIcon::None,
            opts,
            true,
            ControlState::default(),
            &[],
            TreeViewTokens::standard(),
            |_, _, _| Vec::new(),
        );

        let eye_key = tree_trailing_action_node(10, 0);
        let lock_key = tree_trailing_action_node(10, 1);
        assert!(out.sub_hits.iter().any(|sc| sc.node == eye_key));
        assert!(out.sub_hits.iter().any(|sc| sc.node == lock_key));
        assert_eq!(resolve_tree_row_hit(eye_key, &[10, 11, 20]), None);
        assert_eq!(
            resolve_tree_trailing_action_hit(lock_key, &[10, 11, 20], 4),
            Some((10, 1))
        );

        let outcome = st.handle_row_hit_click(
            eye_key,
            TreeSelectionModifiers::NONE,
            true,
            &roots,
            children,
        );
        assert_eq!(
            outcome,
            TreeHitClickOutcome::TrailingAction {
                occurrence_key: 10,
                action_id: 1,
            }
        );
        assert!(
            st.tree.is_expanded(10),
            "clicking trailing icon must not collapse branch"
        );
        assert!(
            st.renaming.is_none(),
            "clicking trailing icon must not start rename"
        );
        assert_eq!(st.selected_ids_ordered(), vec![10]);

        let events = st.drain_events();
        assert_eq!(
            events,
            vec![TreeViewEvent::TrailingActionClicked {
                occurrence_key: 10,
                logical_id: 10,
                action_id: 1,
            }]
        );

        let lock_outcome = st.handle_row_hit_click(
            lock_key,
            TreeSelectionModifiers::CTRL,
            false,
            &roots,
            children,
        );
        assert_eq!(
            lock_outcome,
            TreeHitClickOutcome::TrailingAction {
                occurrence_key: 10,
                action_id: 2,
            }
        );
        assert!(st.tree.is_expanded(10));
        assert!(st.renaming.is_none());
    }
}
