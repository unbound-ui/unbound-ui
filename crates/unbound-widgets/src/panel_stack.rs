use std::collections::BTreeMap;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_anim::{
    IconMotionOverride, IconMotionProfile, MotionCategory, MotionPolicy, RotationDirection,
};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::commands::{builtin_commands, builtin_contexts};
use unbound_input::{
    CursorKind, FocusId, FocusNode, HitRegion, KeyName, PointerButton, TriggerPhase,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::FocusEmit;
use crate::context_menu::{MenuComposer, MenuContribution, MenuSection};
use crate::ergonomics::{
    AlignX, AlignY, PointerModifiers, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent,
    WidgetReduceCtx, WidgetReduceOutcome, WidgetTickOutcome,
};
use crate::icon_renderer::IconDrawCommand;
use crate::menu::{MenuFooter, MenuItem};
use crate::primitive::{glyphs, outlined, surface};
use crate::reorder::{
    DragFinish, DragPhase, DragUpdate, DropPlacement, LinearDropPosition, LinearOrderOverlay,
    LinearReconciledNode, MAX_USER_NODES_PER_CONTAINER, ReorderAxis, ReorderDragSession,
    ReorderMoveDirection, compute_drop_placement_in_rect, reconcile_linear,
};
use crate::shell::{
    WidgetIcon, icon_motion_disabled_m0, icon_motion_state_morph,
    push_widget_icon_command_with_motion_and_opacity,
};
use crate::shortcut_hint_popover::ShortcutHintItem;
use crate::{ControlState, FocusVisualSpec, PointerPhase, WidgetOutput};

pub const PANEL_STACK_HEADER_COMPACT: f32 = 28.0;

pub const PANEL_STACK_HEADER_BALANCED: f32 = 32.0;

pub const PANEL_STACK_HEADER_SPACIOUS: f32 = 40.0;

pub const PANEL_STACK_CORNER_RADIUS: f32 = 4.0;

pub const PANEL_STACK_CARD_GAP: f32 = 4.0;

pub const PANEL_STACK_CHEVRON_SIZE: f32 = 12.0;

pub const PANEL_STACK_ICON_SIZE: f32 = 16.0;

pub const PANEL_STACK_DRAG_HANDLE_SIZE: f32 = 14.0;

pub const PANEL_STACK_BODY_SKIP_EPSILON: f32 = 0.01;

pub const PANEL_STACK_DEFAULT_FLEX_WEIGHT: f32 = 1.0;

pub const PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT: f32 = 80.0;

pub const PANEL_STACK_MENU_EXPAND_ALL: &str = "panel_stack.expand_all";

pub const PANEL_STACK_MENU_COLLAPSE_ALL: &str = "panel_stack.collapse_all";

pub const PANEL_STACK_MENU_EXCLUSIVE: &str = "panel_stack.exclusive_mode";

pub const PANEL_STACK_MENU_RESET_ORDER: &str = "panel_stack.reset_order";

const SECTION_HOST: MenuSection = MenuSection::new("panel_stack.host", 0);
const SECTION_EXPAND: MenuSection = MenuSection::new("panel_stack.expand", 10);
const SECTION_MODE: MenuSection = MenuSection::new("panel_stack.mode", 20);

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PanelSizing {
    Intrinsic {
        min_height: Option<f32>,
        max_height: Option<f32>,
    },
    Flex {
        weight: f32,
        min_height: f32,
    },
}

impl Default for PanelSizing {
    fn default() -> Self {
        Self::intrinsic()
    }
}

impl PanelSizing {
    #[must_use]
    pub const fn intrinsic() -> Self {
        Self::Intrinsic {
            min_height: None,
            max_height: None,
        }
    }

    #[must_use]
    pub const fn intrinsic_clamped(min_height: Option<f32>, max_height: Option<f32>) -> Self {
        Self::Intrinsic {
            min_height,
            max_height,
        }
    }

    #[must_use]
    pub const fn flex() -> Self {
        Self::Flex {
            weight: PANEL_STACK_DEFAULT_FLEX_WEIGHT,
            min_height: PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT,
        }
    }

    #[must_use]
    pub fn flex_weighted(weight: f32, min_height: f32) -> Self {
        let safe_weight = if weight.is_finite() && weight > 0.0 {
            weight
        } else {
            PANEL_STACK_DEFAULT_FLEX_WEIGHT
        };
        let safe_min = if min_height.is_finite() && min_height >= 0.0 {
            min_height
        } else {
            PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT
        };
        Self::Flex {
            weight: safe_weight,
            min_height: safe_min,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanelStackDensity {
    Compact,
    #[default]
    Balanced,
    Spacious,
}

impl PanelStackDensity {
    #[must_use]
    pub const fn header_height(self) -> f32 {
        match self {
            Self::Compact => PANEL_STACK_HEADER_COMPACT,
            Self::Balanced => PANEL_STACK_HEADER_BALANCED,
            Self::Spacious => PANEL_STACK_HEADER_SPACIOUS,
        }
    }

    #[must_use]
    pub const fn horizontal_padding(self) -> f32 {
        match self {
            Self::Compact => 6.0,
            Self::Balanced => 8.0,
            Self::Spacious => 12.0,
        }
    }

    #[must_use]
    pub const fn title_font_size(self) -> f32 {
        match self {
            Self::Compact => 12.0,
            Self::Balanced => 13.0,
            Self::Spacious => 14.0,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanelStackVariant {
    #[default]
    Sidebar,
    Card,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DragHandleVisibility {
    #[default]
    OnHover,
    Always,
    Hidden,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChevronPlacement {
    #[default]
    Leading,
    Trailing,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChevronVisibility {
    #[default]
    Always,
    OnHoverWhenExpanded,
    OnHover,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HeaderTrailingVisibility {
    #[default]
    Always,
    OnHover,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanelHeaderTitleStyle {
    #[default]
    Prominent,
    Subtle,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanelHeaderVisibility {
    #[default]
    Visible,
    HoverOnly,
    Hidden,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackItem {
    pub id: String,
    pub title: String,
    pub icon: WidgetIcon,
    pub sizing: PanelSizing,
    pub default_expanded: bool,
    pub collapsible: bool,
    pub draggable: bool,
    pub header_visibility: PanelHeaderVisibility,
    pub content_empty: bool,
    pub cap_flex_to_content: bool,
    pub max_content_height: Option<f32>,
}

impl PanelStackItem {
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: WidgetIcon::None,
            sizing: PanelSizing::intrinsic(),
            default_expanded: true,
            collapsible: true,
            draggable: true,
            header_visibility: PanelHeaderVisibility::Visible,
            content_empty: false,
            cap_flex_to_content: false,
            max_content_height: None,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = icon;
        self
    }

    #[must_use]
    pub const fn with_sizing(mut self, sizing: PanelSizing) -> Self {
        self.sizing = sizing;
        self
    }

    #[must_use]
    pub const fn with_default_expanded(mut self, default_expanded: bool) -> Self {
        self.default_expanded = default_expanded;
        self
    }

    #[must_use]
    pub const fn with_collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    #[must_use]
    pub const fn with_draggable(mut self, draggable: bool) -> Self {
        self.draggable = draggable;
        self
    }

    #[must_use]
    pub const fn with_header_visibility(mut self, visibility: PanelHeaderVisibility) -> Self {
        self.header_visibility = visibility;
        self
    }

    #[must_use]
    pub const fn with_content_empty(mut self, content_empty: bool) -> Self {
        self.content_empty = content_empty;
        self
    }

    #[must_use]
    pub const fn with_cap_flex_to_content(mut self, cap_flex_to_content: bool) -> Self {
        self.cap_flex_to_content = cap_flex_to_content;
        self
    }

    #[must_use]
    pub fn with_max_content_height(mut self, max_content_height: Option<f32>) -> Self {
        self.max_content_height = max_content_height.filter(|h| h.is_finite() && *h >= 0.0);
        if self.max_content_height.is_some() {
            self.cap_flex_to_content = true;
        }
        self
    }

    #[must_use]
    pub const fn forces_expanded(&self) -> bool {
        !self.collapsible
            || (matches!(self.header_visibility, PanelHeaderVisibility::Hidden)
                && !self.content_empty)
    }

    #[must_use]
    pub const fn is_header_hidden(&self, is_expanded: bool) -> bool {
        matches!(self.header_visibility, PanelHeaderVisibility::Hidden)
            && is_expanded
            && !self.content_empty
    }

    #[must_use]
    pub const fn is_header_hover_hidden(
        &self,
        is_expanded: bool,
        panel_hovered: bool,
        is_drag_source: bool,
        header_focused: bool,
    ) -> bool {
        matches!(self.header_visibility, PanelHeaderVisibility::HoverOnly)
            && is_expanded
            && !self.content_empty
            && !panel_hovered
            && !is_drag_source
            && !header_focused
    }

    #[must_use]
    pub fn effective_flex_max_height(&self, measured_body_height: Option<f32>) -> Option<f32> {
        if !matches!(self.sizing, PanelSizing::Flex { .. }) {
            return None;
        }
        let explicit = self.max_content_height.filter(|h| h.is_finite() && *h >= 0.0);
        let measured = if self.cap_flex_to_content {
            measured_body_height.filter(|h| h.is_finite() && *h >= 0.0)
        } else {
            None
        };
        match (explicit, measured) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelStackLabels {
    pub expand_all: String,
    pub collapse_all: String,
    pub single_expand_mode: String,
    pub reset_order: String,
    pub a11y_expanded: String,
    pub a11y_collapsed: String,
    pub a11y_moved_template: String,
    pub shortcut_popover_title: String,
    pub shortcut_popover_description: String,
    pub shortcut_solo_invert: String,
    pub shortcut_toggle_expand: String,
    pub shortcut_drag_reorder: String,
    pub shortcut_reorder: String,
    pub shortcut_trigger_accessible_name: String,
}

impl Default for PanelStackLabels {
    fn default() -> Self {
        Self {
            expand_all: "Expand All".to_owned(),
            collapse_all: "Collapse All".to_owned(),
            single_expand_mode: "Single-Expand Mode".to_owned(),
            reset_order: "Reset Panel Order".to_owned(),
            a11y_expanded: "Expanded".to_owned(),
            a11y_collapsed: "Collapsed".to_owned(),
            a11y_moved_template: "Moved {title} to position {position} of {total}".to_owned(),
            shortcut_popover_title: "Panel Stack Shortcuts".to_owned(),
            shortcut_popover_description:
                "Use keyboard or modifier clicks on panel headers for quick control.".to_owned(),
            shortcut_solo_invert: "Solo / Invert".to_owned(),
            shortcut_toggle_expand: "Expand / Collapse".to_owned(),
            shortcut_drag_reorder: "Drag Header to Reorder".to_owned(),
            shortcut_reorder: "Move Panel Up / Down".to_owned(),
            shortcut_trigger_accessible_name: "Panel stack keyboard shortcuts".to_owned(),
        }
    }
}

impl PanelStackLabels {
    #[must_use]
    pub fn format_moved_announcement(&self, title: &str, position: usize, total: usize) -> String {
        self.fmt_a11y_moved_template(title, position, total)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelStackMenuContext {
    pub target_panel_id: String,
    pub is_expanded: bool,
    pub exclusive_mode: bool,
    pub has_custom_order: bool,
    pub allow_reorder: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PanelStackMenuAction {
    ExpandAll,
    CollapseAll,
    ToggleExclusiveMode,
    ResetOrder,
}

impl PanelStackMenuAction {
    #[must_use]
    pub fn from_menu_id(id: &str) -> Option<Self> {
        match id {
            PANEL_STACK_MENU_EXPAND_ALL => Some(Self::ExpandAll),
            PANEL_STACK_MENU_COLLAPSE_ALL => Some(Self::CollapseAll),
            PANEL_STACK_MENU_EXCLUSIVE => Some(Self::ToggleExclusiveMode),
            PANEL_STACK_MENU_RESET_ORDER => Some(Self::ResetOrder),
            _ => None,
        }
    }
}

#[must_use]
pub fn build_panel_stack_context_menu(
    ctx: &PanelStackMenuContext,
    labels: &PanelStackLabels,
    host_items: Vec<MenuItem>,
) -> Vec<MenuItem> {
    let mut composer = MenuComposer::<PanelStackMenuContext>::new();

    if !host_items.is_empty() {
        composer.register_fn(move |_ctx, out| {
            for (idx, item) in host_items.iter().enumerate() {
                out.push(MenuContribution::new(
                    SECTION_HOST,
                    i32::try_from(idx).unwrap_or(i32::MAX),
                    item.clone(),
                ));
            }
        });
    }

    let expand_label = labels.expand_all.clone();
    let collapse_label = labels.collapse_all.clone();
    composer.register_fn(move |_ctx, out| {
        out.push(MenuContribution::new(
            SECTION_EXPAND,
            0,
            MenuItem::action(expand_label.clone())
                .with_id(PANEL_STACK_MENU_EXPAND_ALL)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::ChevronDown)),
        ));
        out.push(MenuContribution::new(
            SECTION_EXPAND,
            1,
            MenuItem::action(collapse_label.clone())
                .with_id(PANEL_STACK_MENU_COLLAPSE_ALL)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::ChevronUp)),
        ));
    });

    let exclusive_label = labels.single_expand_mode.clone();
    let reset_label = labels.reset_order.clone();
    composer.register_fn(move |menu_ctx, out| {
        out.push(MenuContribution::new(
            SECTION_MODE,
            0,
            MenuItem::switch(
                PANEL_STACK_MENU_EXCLUSIVE,
                exclusive_label.clone(),
                menu_ctx.exclusive_mode,
            ),
        ));
        if menu_ctx.allow_reorder {
            out.push(MenuContribution::new(
                SECTION_MODE,
                1,
                MenuItem::action(reset_label.clone())
                    .with_id(PANEL_STACK_MENU_RESET_ORDER)
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::ResetView))
                    .with_disabled(!menu_ctx.has_custom_order),
            ));
        }
    });

    composer.compose(ctx)
}

#[must_use]
pub fn build_panel_stack_context_menu_footer(
    ctx: &PanelStackMenuContext,
    labels: &PanelStackLabels,
) -> MenuFooter {
    let mut shortcuts = vec![
        ShortcutHintItem::new(labels.shortcut_solo_invert.clone(), "Alt+Left Click"),
        ShortcutHintItem::new(labels.shortcut_toggle_expand.clone(), "Enter / Space"),
    ];
    if ctx.allow_reorder {
        shortcuts.push(ShortcutHintItem::new(
            labels.shortcut_drag_reorder.clone(),
            "mouse-left:Drag",
        ));
        shortcuts.push(ShortcutHintItem::new(
            labels.shortcut_reorder.clone(),
            "Alt+Up / Alt+Down",
        ));
    }
    MenuFooter::new()
        .with_shortcut_popover_title(labels.shortcut_popover_title.clone())
        .with_shortcut_popover_description(labels.shortcut_popover_description.clone())
        .with_shortcut_trigger_accessible_name(labels.shortcut_trigger_accessible_name.clone())
        .with_shortcuts(shortcuts)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelStackPointerOutcome {
    None,
    Toggled { panel_id: String },
    SoloOrInverted { panel_id: String },
    Dropped { source_id: String, reordered: bool },
}

#[must_use]
pub fn sanitize_flex_weights(weights: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    weights
        .iter()
        .filter(|(_, w)| w.is_finite() && **w > 0.0)
        .map(|(k, &w)| (k.clone(), w))
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackState {
    pub order: LinearOrderOverlay,
    pub expanded: BTreeMap<String, bool>,
    pub flex_weights: BTreeMap<String, f32>,
    pub exclusive_mode: bool,
    pub anim_progress: BTreeMap<String, f32>,
    pub drag: ReorderDragSession,
    revision: u64,
    dirty: bool,
    live_announcement: Option<String>,
    pending_alt_click: bool,
    pending_static_click_panel: Option<String>,
}

impl Default for PanelStackState {
    fn default() -> Self {
        Self::new()
    }
}

impl PanelStackState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            order: LinearOrderOverlay::new(),
            expanded: BTreeMap::new(),
            flex_weights: BTreeMap::new(),
            exclusive_mode: false,
            anim_progress: BTreeMap::new(),
            drag: ReorderDragSession::new(ReorderAxis::Vertical),
            revision: 0,
            dirty: false,
            live_announcement: None,
            pending_alt_click: false,
            pending_static_click_panel: None,
        }
    }

    #[must_use]
    pub fn from_persisted(
        order: LinearOrderOverlay,
        expanded: BTreeMap<String, bool>,
        exclusive_mode: bool,
    ) -> Self {
        Self::from_persisted_with_weights(order, expanded, exclusive_mode, &BTreeMap::new())
    }

    #[must_use]
    pub fn from_persisted_with_weights(
        order: LinearOrderOverlay,
        expanded: BTreeMap<String, bool>,
        exclusive_mode: bool,
        flex_weights: &BTreeMap<String, f32>,
    ) -> Self {
        let anim_progress = expanded
            .iter()
            .map(|(k, &is_open)| (k.clone(), if is_open { 1.0 } else { 0.0 }))
            .collect();
        Self {
            order,
            expanded,
            flex_weights: sanitize_flex_weights(flex_weights),
            exclusive_mode,
            anim_progress,
            drag: ReorderDragSession::new(ReorderAxis::Vertical),
            revision: 0,
            dirty: false,
            live_announcement: None,
            pending_alt_click: false,
            pending_static_click_panel: None,
        }
    }

    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    #[must_use]
    pub fn live_announcement(&self) -> Option<&str> {
        self.live_announcement.as_deref()
    }

    pub fn take_live_announcement(&mut self) -> Option<String> {
        self.live_announcement.take()
    }

    fn mark_committed(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.dirty = true;
    }

    pub fn sync_items(&mut self, items: &[PanelStackItem]) -> Vec<String> {
        let source_ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        let reconciled = reconcile_linear(&source_ids, &self.order, MAX_USER_NODES_PER_CONTAINER);
        if !self.order.is_empty() {
            self.order = reconciled.export_overlay;
        }
        for item in items {
            let initial_open = if !item.collapsible {
                true
            } else {
                *self
                    .expanded
                    .entry(item.id.clone())
                    .or_insert(item.default_expanded)
            };
            if !item.collapsible {
                self.expanded.insert(item.id.clone(), true);
                self.anim_progress.insert(item.id.clone(), 1.0);
            } else {
                self.anim_progress
                    .entry(item.id.clone())
                    .or_insert(if initial_open { 1.0 } else { 0.0 });
            }
        }
        reconciled
            .projected
            .into_iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(id) => Some(id),
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect()
    }

    #[must_use]
    pub fn ordered_ids(&self, items: &[PanelStackItem]) -> Vec<String> {
        let source_ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        let reconciled = reconcile_linear(&source_ids, &self.order, MAX_USER_NODES_PER_CONTAINER);
        reconciled
            .projected
            .into_iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(id) => Some(id),
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect()
    }

    #[must_use]
    pub fn has_custom_order(&self, items: &[PanelStackItem]) -> bool {
        if self.order.is_empty() {
            return false;
        }
        let projected = self.ordered_ids(items);
        let default_ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        projected.len() == default_ids.len()
            && projected
                .iter()
                .zip(default_ids.iter())
                .any(|(actual, expected)| actual.as_str() != *expected)
    }

    #[must_use]
    pub fn is_expanded(&self, item: &PanelStackItem) -> bool {
        if item.forces_expanded() {
            return true;
        }
        self.expanded
            .get(&item.id)
            .copied()
            .unwrap_or(item.default_expanded)
    }

    #[must_use]
    pub fn progress(&self, item: &PanelStackItem) -> f32 {
        if item.forces_expanded() {
            return 1.0;
        }
        let fallback = if self.is_expanded(item) { 1.0 } else { 0.0 };
        self.anim_progress
            .get(&item.id)
            .copied()
            .unwrap_or(fallback)
            .clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn should_build_body(&self, item: &PanelStackItem) -> bool {
        item.forces_expanded() || self.progress(item) >= PANEL_STACK_BODY_SKIP_EPSILON
    }

    #[must_use]
    pub fn menu_context(
        &self,
        target_panel_id: &str,
        allow_reorder: bool,
        items: &[PanelStackItem],
    ) -> PanelStackMenuContext {
        let is_expanded = items
            .iter()
            .find(|it| it.id == target_panel_id)
            .is_some_and(|it| self.is_expanded(it));
        PanelStackMenuContext {
            target_panel_id: target_panel_id.to_owned(),
            is_expanded,
            exclusive_mode: self.exclusive_mode,
            has_custom_order: self.has_custom_order(items),
            allow_reorder,
        }
    }

    pub fn toggle_panel(&mut self, id: &str, items: &[PanelStackItem]) -> bool {
        let Some(target) = items.iter().find(|it| it.id == id) else {
            return false;
        };
        if !target.collapsible {
            return false;
        }
        let next = !self.is_expanded(target);
        if next && self.exclusive_mode {
            for item in items {
                if item.collapsible {
                    self.expanded.insert(item.id.clone(), item.id == id);
                }
            }
        } else {
            self.expanded.insert(target.id.clone(), next);
        }
        self.mark_committed();
        true
    }

    pub fn solo_or_invert_toggle(&mut self, id: &str, items: &[PanelStackItem]) -> bool {
        let Some(target) = items.iter().find(|it| it.id == id) else {
            return false;
        };
        if !target.collapsible {
            return false;
        }
        let collapsible: Vec<&PanelStackItem> = items.iter().filter(|it| it.collapsible).collect();
        if collapsible.len() <= 1 {
            return self.toggle_panel(id, items);
        }

        let target_open = self.is_expanded(target);
        let other_open_count = collapsible
            .iter()
            .filter(|it| it.id != id && self.is_expanded(it))
            .count();
        let other_collapsible_count = collapsible.len().saturating_sub(1);

        if target_open && other_open_count == 0 {
            for item in &collapsible {
                self.expanded.insert(item.id.clone(), item.id != id);
            }
            if self.exclusive_mode && other_collapsible_count >= 2 {
                self.exclusive_mode = false;
            }
        } else {
            for item in &collapsible {
                self.expanded.insert(item.id.clone(), item.id == id);
            }
        }

        self.mark_committed();
        true
    }

    pub fn expand_all(&mut self, items: &[PanelStackItem]) -> bool {
        let mut changed = false;
        let mut collapsible_count = 0usize;
        for item in items {
            if item.collapsible {
                collapsible_count = collapsible_count.saturating_add(1);
                if !self.is_expanded(item) {
                    changed = true;
                }
                self.expanded.insert(item.id.clone(), true);
            }
        }
        if self.exclusive_mode && collapsible_count >= 2 {
            self.exclusive_mode = false;
            changed = true;
        }
        if changed {
            self.mark_committed();
        }
        changed
    }

    pub fn collapse_all(&mut self, items: &[PanelStackItem]) -> bool {
        let mut changed = false;
        for item in items {
            if item.collapsible {
                if self.is_expanded(item) {
                    changed = true;
                }
                self.expanded.insert(item.id.clone(), false);
            }
        }
        if changed {
            self.mark_committed();
        }
        changed
    }

    pub fn set_exclusive_mode(
        &mut self,
        enabled: bool,
        preferred_panel_id: Option<&str>,
        items: &[PanelStackItem],
    ) -> bool {
        let mut changed = self.exclusive_mode != enabled;
        self.exclusive_mode = enabled;

        if enabled {
            let ordered = self.ordered_ids(items);
            let expanded_collapsible: Vec<String> = ordered
                .into_iter()
                .filter(|id| {
                    items
                        .iter()
                        .find(|it| it.id == *id)
                        .is_some_and(|it| it.collapsible && self.is_expanded(it))
                })
                .collect();

            if expanded_collapsible.len() > 1 {
                let keep_id = preferred_panel_id
                    .filter(|pref| expanded_collapsible.iter().any(|id| id == pref))
                    .map(ToOwned::to_owned)
                    .or_else(|| expanded_collapsible.first().cloned());

                if let Some(keep) = keep_id {
                    for id in expanded_collapsible {
                        if id != keep {
                            self.expanded.insert(id, false);
                            changed = true;
                        }
                    }
                }
            }
        }

        if changed {
            self.mark_committed();
        }
        changed
    }

    pub fn reset_order(&mut self, items: &[PanelStackItem]) -> bool {
        let had_custom = self.has_custom_order(items);
        if !had_custom && self.order.is_empty() {
            return false;
        }
        self.order = LinearOrderOverlay::new();
        if had_custom {
            self.mark_committed();
        }
        had_custom
    }

    #[must_use]
    pub fn effective_flex_weight(&self, panel_id: &str, default_weight: f32) -> f32 {
        if let Some(&w) = self.flex_weights.get(panel_id)
            && w.is_finite()
            && w > 0.0
        {
            return w;
        }
        if default_weight.is_finite() && default_weight > 0.0 {
            default_weight
        } else {
            PANEL_STACK_DEFAULT_FLEX_WEIGHT
        }
    }

    pub fn set_flex_weight(&mut self, panel_id: &str, weight: f32) -> bool {
        if !weight.is_finite() || weight <= 0.0 {
            return false;
        }
        let changed = self
            .flex_weights
            .get(panel_id)
            .is_none_or(|prev| (*prev - weight).abs() > 1e-5);
        if changed {
            self.flex_weights.insert(panel_id.to_owned(), weight);
            self.mark_committed();
        }
        changed
    }

    pub fn reset_flex_weight_pair(&mut self, upper_id: &str, lower_id: &str) -> bool {
        let removed_upper = self.flex_weights.remove(upper_id).is_some();
        let removed_lower = self.flex_weights.remove(lower_id).is_some();
        let changed = removed_upper || removed_lower;
        if changed {
            self.mark_committed();
        }
        changed
    }

    #[expect(clippy::too_many_arguments)]
    pub fn resize_flex_pair(
        &mut self,
        upper_id: &str,
        lower_id: &str,
        upper_height: f32,
        lower_height: f32,
        upper_min: f32,
        lower_min: f32,
        delta_y: f32,
        default_upper_weight: f32,
        default_lower_weight: f32,
    ) -> bool {
        self.resize_flex_pair_clamped(
            upper_id,
            lower_id,
            upper_height,
            lower_height,
            upper_min,
            lower_min,
            None,
            None,
            delta_y,
            default_upper_weight,
            default_lower_weight,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn resize_flex_pair_clamped(
        &mut self,
        upper_id: &str,
        lower_id: &str,
        upper_height: f32,
        lower_height: f32,
        upper_min: f32,
        lower_min: f32,
        upper_max: Option<f32>,
        lower_max: Option<f32>,
        delta_y: f32,
        default_upper_weight: f32,
        default_lower_weight: f32,
    ) -> bool {
        if !upper_height.is_finite()
            || !lower_height.is_finite()
            || !delta_y.is_finite()
            || upper_height < 0.0
            || lower_height < 0.0
        {
            return false;
        }
        let total_height = upper_height + lower_height;
        if total_height <= 1e-4 {
            return false;
        }
        let safe_upper_min = if upper_min.is_finite() && upper_min >= 0.0 {
            upper_min
        } else {
            0.0
        };
        let safe_lower_min = if lower_min.is_finite() && lower_min >= 0.0 {
            lower_min
        } else {
            0.0
        };
        let safe_upper_max = upper_max.filter(|h| h.is_finite() && *h >= 0.0);
        let safe_lower_max = lower_max.filter(|h| h.is_finite() && *h >= 0.0);
        let mut min_upper_allowed = safe_upper_min.min(total_height);
        if let Some(l_max) = safe_lower_max {
            min_upper_allowed = min_upper_allowed.max((total_height - l_max).clamp(0.0, total_height));
        }
        let mut max_upper_allowed = (total_height - safe_lower_min).clamp(0.0, total_height);
        if let Some(u_max) = safe_upper_max {
            max_upper_allowed = max_upper_allowed.min(u_max.min(total_height));
        }
        if max_upper_allowed < min_upper_allowed {
            min_upper_allowed = max_upper_allowed;
        }
        let next_upper_h = (upper_height + delta_y).clamp(min_upper_allowed, max_upper_allowed);
        let next_lower_h = (total_height - next_upper_h).max(0.0);

        let w_upper = self.effective_flex_weight(upper_id, default_upper_weight);
        let w_lower = self.effective_flex_weight(lower_id, default_lower_weight);
        let w_sum = w_upper + w_lower;
        if !w_sum.is_finite() || w_sum <= 1e-6 {
            return false;
        }
        let min_w = (w_sum * 1e-4).max(1e-4);
        let raw_upper_w = w_sum * (next_upper_h / total_height);
        let next_upper_w = raw_upper_w.clamp(min_w, (w_sum - min_w).max(min_w));
        let next_lower_w = (w_sum - next_upper_w).max(min_w);

        let changed = self
            .flex_weights
            .get(upper_id)
            .is_none_or(|prev| (*prev - next_upper_w).abs() > 1e-5)
            || self
                .flex_weights
                .get(lower_id)
                .is_none_or(|prev| (*prev - next_lower_w).abs() > 1e-5)
            || (next_upper_h - upper_height).abs() > 1e-4
            || (next_lower_h - lower_height).abs() > 1e-4;
        if changed {
            self.flex_weights.insert(upper_id.to_owned(), next_upper_w);
            self.flex_weights.insert(lower_id.to_owned(), next_lower_w);
            self.mark_committed();
        }
        changed
    }

    pub fn apply_menu_action(
        &mut self,
        action: PanelStackMenuAction,
        target_panel_id: &str,
        items: &[PanelStackItem],
    ) -> bool {
        match action {
            PanelStackMenuAction::ExpandAll => self.expand_all(items),
            PanelStackMenuAction::CollapseAll => self.collapse_all(items),
            PanelStackMenuAction::ToggleExclusiveMode => {
                self.set_exclusive_mode(!self.exclusive_mode, Some(target_panel_id), items)
            }
            PanelStackMenuAction::ResetOrder => self.reset_order(items),
        }
    }

    #[must_use]
    pub fn pending_press_panel_id(&self) -> Option<&str> {
        self.pending_static_click_panel
            .as_deref()
            .or_else(|| self.drag.source_id())
    }

    pub fn begin_header_press_at(
        &mut self,
        panel_id: &str,
        pointer: Vec2,
        modifiers: PointerModifiers,
        allow_reorder: bool,
        items: &[PanelStackItem],
        now_ms: u64,
    ) -> bool {
        let Some(item) = items.iter().find(|it| it.id == panel_id) else {
            return false;
        };
        self.pending_alt_click = modifiers.alt;
        if allow_reorder && item.draggable {
            self.pending_static_click_panel = None;
            self.drag.begin_press_at(panel_id, pointer, now_ms);
        } else {
            self.drag.cancel();
            self.pending_static_click_panel = Some(panel_id.to_owned());
        }
        true
    }

    pub fn begin_header_press(
        &mut self,
        panel_id: &str,
        pointer: Vec2,
        modifiers: PointerModifiers,
        allow_reorder: bool,
        items: &[PanelStackItem],
    ) -> bool {
        self.begin_header_press_at(panel_id, pointer, modifiers, allow_reorder, items, 0)
    }

    pub fn update_header_drag_at(
        &mut self,
        pointer: Vec2,
        panel_rects: &[(String, Rect)],
        now_ms: u64,
    ) -> DragUpdate {
        let update = self.drag.update_pointer_at(pointer, now_ms);
        if self.drag.is_dragging() {
            let source_id = self.drag.source_id().map(ToOwned::to_owned);
            let mut resolved_target = None;
            for (target_id, rect) in panel_rects {
                if source_id.as_deref() == Some(target_id.as_str()) {
                    continue;
                }
                if pointer.y >= rect.origin.y && pointer.y <= rect.max().y {
                    let placement = compute_drop_placement_in_rect(
                        pointer,
                        *rect,
                        ReorderAxis::Vertical,
                        false,
                    );
                    resolved_target = Some(crate::reorder::ReorderDropTarget::new(
                        target_id.clone(),
                        placement,
                    ));
                    break;
                }
            }
            if resolved_target.is_none() && !panel_rects.is_empty() {
                if let Some((_, first_rect)) = panel_rects.first()
                    && pointer.y < first_rect.origin.y
                {
                    if let Some((first_non_src, _)) = panel_rects
                        .iter()
                        .find(|(id, _)| source_id.as_deref() != Some(id.as_str()))
                    {
                        resolved_target = Some(crate::reorder::ReorderDropTarget::new(
                            first_non_src.clone(),
                            DropPlacement::Before,
                        ));
                    }
                } else if let Some((_, last_rect)) = panel_rects.last()
                    && pointer.y > last_rect.max().y
                {
                    if let Some((last_non_src, _)) = panel_rects
                        .iter()
                        .rev()
                        .find(|(id, _)| source_id.as_deref() != Some(id.as_str()))
                    {
                        resolved_target = Some(crate::reorder::ReorderDropTarget::new(
                            last_non_src.clone(),
                            DropPlacement::After,
                        ));
                    }
                }
            }
            self.drag.set_drop_target(resolved_target);
        }
        update
    }

    pub fn update_header_drag(
        &mut self,
        pointer: Vec2,
        panel_rects: &[(String, Rect)],
    ) -> DragUpdate {
        self.update_header_drag_at(pointer, panel_rects, 250)
    }

    pub fn finish_header_pointer_up_at(
        &mut self,
        items: &[PanelStackItem],
        now_ms: u64,
    ) -> PanelStackPointerOutcome {
        let was_alt = self.pending_alt_click;
        self.pending_alt_click = false;

        if let Some(static_panel_id) = self.pending_static_click_panel.take() {
            return if was_alt {
                if self.solo_or_invert_toggle(&static_panel_id, items) {
                    PanelStackPointerOutcome::SoloOrInverted {
                        panel_id: static_panel_id,
                    }
                } else {
                    PanelStackPointerOutcome::None
                }
            } else if self.toggle_panel(&static_panel_id, items) {
                PanelStackPointerOutcome::Toggled {
                    panel_id: static_panel_id,
                }
            } else {
                PanelStackPointerOutcome::None
            };
        }

        match self.drag.finish_pointer_up_at(now_ms) {
            DragFinish::None => PanelStackPointerOutcome::None,
            DragFinish::Click { item_id } => {
                if was_alt {
                    if self.solo_or_invert_toggle(&item_id, items) {
                        PanelStackPointerOutcome::SoloOrInverted { panel_id: item_id }
                    } else {
                        PanelStackPointerOutcome::None
                    }
                } else if self.toggle_panel(&item_id, items) {
                    PanelStackPointerOutcome::Toggled { panel_id: item_id }
                } else {
                    PanelStackPointerOutcome::None
                }
            }
            DragFinish::Drop { source_id, target } => {
                let mut reordered = false;
                if let Some(drop_target) = target {
                    let linear_pos = match drop_target.placement {
                        DropPlacement::Before | DropPlacement::IntoGroup => {
                            LinearDropPosition::Before
                        }
                        DropPlacement::After => LinearDropPosition::After,
                    };
                    let before_order = self.ordered_ids(items);
                    self.ensure_order_materialized(items);
                    let moved =
                        self.order
                            .move_node(&source_id, &drop_target.target_id, linear_pos);
                    if moved {
                        let after_order = self.ordered_ids(items);
                        if after_order != before_order {
                            reordered = true;
                            self.mark_committed();
                        }
                    }
                }
                PanelStackPointerOutcome::Dropped {
                    source_id,
                    reordered,
                }
            }
        }
    }

    pub fn finish_header_pointer_up(
        &mut self,
        items: &[PanelStackItem],
    ) -> PanelStackPointerOutcome {
        self.finish_header_pointer_up_at(items, 400)
    }

    pub fn cancel_drag(&mut self) -> bool {
        self.pending_alt_click = false;
        let had_static = self.pending_static_click_panel.take().is_some();
        let had_drag = self.drag.cancel();
        had_static || had_drag
    }

    pub fn reorder_keyboard(
        &mut self,
        panel_id: &str,
        direction: ReorderMoveDirection,
        allow_reorder: bool,
        items: &[PanelStackItem],
        labels: &PanelStackLabels,
    ) -> bool {
        if !allow_reorder {
            return false;
        }
        let Some(item) = items.iter().find(|it| it.id == panel_id) else {
            return false;
        };
        if !item.draggable {
            return false;
        }
        let before_order = self.ordered_ids(items);
        let Some(pos) = before_order.iter().position(|id| id == panel_id) else {
            return false;
        };
        let (target_id, linear_pos) = match direction {
            ReorderMoveDirection::Up => {
                if pos == 0 {
                    return false;
                }
                (&before_order[pos - 1], LinearDropPosition::Before)
            }
            ReorderMoveDirection::Down => {
                if pos + 1 >= before_order.len() {
                    return false;
                }
                (&before_order[pos + 1], LinearDropPosition::After)
            }
            ReorderMoveDirection::Top => {
                if pos == 0 {
                    return false;
                }
                (&before_order[0], LinearDropPosition::Before)
            }
            ReorderMoveDirection::Bottom => {
                if pos + 1 >= before_order.len() {
                    return false;
                }
                (
                    &before_order[before_order.len() - 1],
                    LinearDropPosition::After,
                )
            }
        };
        self.ensure_order_materialized(items);
        if !self.order.move_node(panel_id, target_id, linear_pos) {
            return false;
        }
        let after_order = self.ordered_ids(items);
        if after_order == before_order {
            return false;
        }
        if let Some(pos_idx) = after_order.iter().position(|id| id == panel_id) {
            self.live_announcement = Some(labels.format_moved_announcement(
                &item.title,
                pos_idx.saturating_add(1),
                after_order.len(),
            ));
        }
        self.mark_committed();
        true
    }

    pub fn tick_with_policy(
        &mut self,
        dt: f32,
        policy: MotionPolicy,
        items: &[PanelStackItem],
    ) -> WidgetTickOutcome {
        let snap = policy.should_snap_for(MotionCategory::Movement, false);
        let scaled_dt = policy.effective_dt_for(MotionCategory::Movement, dt);
        let mut any_changed = false;
        let mut any_animating = false;

        for item in items {
            let target = if self.is_expanded(item) { 1.0 } else { 0.0 };
            let entry = self.anim_progress.entry(item.id.clone()).or_insert(target);
            if item.forces_expanded() || snap {
                if (*entry - target).abs() > f32::EPSILON {
                    *entry = target;
                    any_changed = true;
                }
                continue;
            }
            let diff = target - *entry;
            if diff.abs() <= 0.008 {
                if (*entry - target).abs() > f32::EPSILON {
                    *entry = target;
                    any_changed = true;
                }
            } else {
                if dt > 0.0 {
                    *entry = (*entry + diff * (scaled_dt * 30.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                    any_changed = true;
                }
                any_animating = true;
            }
        }

        if any_animating {
            WidgetTickOutcome::relayout_and_continue()
        } else if any_changed {
            WidgetTickOutcome {
                repaint: true,
                relayout: true,
                keep_animating: false,
            }
        } else {
            WidgetTickOutcome::IDLE
        }
    }

    fn ensure_order_materialized(&mut self, items: &[PanelStackItem]) {
        let source_ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        let reconciled = reconcile_linear(&source_ids, &self.order, MAX_USER_NODES_PER_CONTAINER);
        self.order = reconciled.export_overlay;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PanelStackHeaderAction {
    Toggle,
    SoloOrInvert,
    OpenContextMenu(Vec2),
    Reorder(ReorderMoveDirection),
    CancelDrag,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelStackHeaderState {
    pub pending_action: Option<PanelStackHeaderAction>,
    pressed_origin: Option<Vec2>,
    pressed_alt: bool,
}

impl PanelStackHeaderState {
    pub fn take_action(&mut self) -> Option<PanelStackHeaderAction> {
        self.pending_action.take()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackHeaderWidget {
    pub panel_id: String,
    pub title: String,
    pub icon: WidgetIcon,
    pub expanded: bool,
    pub collapsible: bool,
    pub allow_reorder: bool,
    pub draggable: bool,
    pub dragging: bool,
    pub density: PanelStackDensity,
    pub variant: PanelStackVariant,
    pub title_style: PanelHeaderTitleStyle,
    pub drag_handle_visibility: DragHandleVisibility,
    pub chevron_visibility: ChevronVisibility,
    pub chevron_placement: ChevronPlacement,
    pub chevron_active_override: Option<bool>,
    pub show_bottom_divider: bool,
    pub show_card_chrome: bool,
    pub show_surface_bg: bool,
    pub position_in_set: Option<(usize, usize)>,
    pub z: u16,
}

impl PanelStackHeaderWidget {
    #[must_use]
    pub fn new(panel_id: impl Into<String>, title: impl Into<String>, expanded: bool) -> Self {
        Self {
            panel_id: panel_id.into(),
            title: title.into(),
            icon: WidgetIcon::None,
            expanded,
            collapsible: true,
            allow_reorder: true,
            draggable: true,
            dragging: false,
            density: PanelStackDensity::Balanced,
            variant: PanelStackVariant::Sidebar,
            title_style: PanelHeaderTitleStyle::Prominent,
            drag_handle_visibility: DragHandleVisibility::OnHover,
            chevron_visibility: ChevronVisibility::Always,
            chevron_placement: ChevronPlacement::Leading,
            chevron_active_override: None,
            show_bottom_divider: true,
            show_card_chrome: true,
            show_surface_bg: true,
            position_in_set: None,
            z: 600,
        }
    }

    #[must_use]
    pub fn from_item(item: &PanelStackItem, expanded: bool) -> Self {
        Self::new(item.id.clone(), item.title.clone(), expanded)
            .with_icon(item.icon.clone())
            .with_collapsible(item.collapsible)
            .with_draggable(item.draggable)
    }

    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = icon;
        self
    }

    #[must_use]
    pub const fn with_collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    #[must_use]
    pub const fn with_allow_reorder(mut self, allow_reorder: bool) -> Self {
        self.allow_reorder = allow_reorder;
        self
    }

    #[must_use]
    pub const fn with_draggable(mut self, draggable: bool) -> Self {
        self.draggable = draggable;
        self
    }

    #[must_use]
    pub const fn with_dragging(mut self, dragging: bool) -> Self {
        self.dragging = dragging;
        self
    }

    #[must_use]
    pub const fn with_title_style(mut self, style: PanelHeaderTitleStyle) -> Self {
        self.title_style = style;
        self
    }

    #[must_use]
    const fn title_font_weight(&self) -> u16 {
        match self.title_style {
            PanelHeaderTitleStyle::Prominent => 600,
            PanelHeaderTitleStyle::Subtle => 400,
        }
    }

    #[must_use]
    pub const fn with_density(mut self, density: PanelStackDensity) -> Self {
        self.density = density;
        self
    }

    #[must_use]
    pub const fn with_variant(mut self, variant: PanelStackVariant) -> Self {
        self.variant = variant;
        self
    }

    #[must_use]
    pub const fn with_drag_handle_visibility(mut self, visibility: DragHandleVisibility) -> Self {
        self.drag_handle_visibility = visibility;
        self
    }

    #[must_use]
    pub const fn with_chevron_visibility(mut self, visibility: ChevronVisibility) -> Self {
        self.chevron_visibility = visibility;
        self
    }

    #[must_use]
    pub const fn with_chevron_placement(mut self, placement: ChevronPlacement) -> Self {
        self.chevron_placement = placement;
        self
    }

    #[must_use]
    pub const fn with_chevron_active(mut self, active: bool) -> Self {
        self.chevron_active_override = Some(active);
        self
    }

    #[must_use]
    pub const fn with_bottom_divider(mut self, show: bool) -> Self {
        self.show_bottom_divider = show;
        self
    }

    #[must_use]
    pub const fn with_card_chrome(mut self, show: bool) -> Self {
        self.show_card_chrome = show;
        self
    }

    #[must_use]
    pub const fn with_surface_bg(mut self, show: bool) -> Self {
        self.show_surface_bg = show;
        self
    }

    #[must_use]
    pub const fn with_position_in_set(mut self, position: usize, total: usize) -> Self {
        self.position_in_set = Some((position, total));
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn can_reorder(&self) -> bool {
        self.allow_reorder && self.draggable
    }
}

#[must_use]
pub fn emit_panel_stack_header(
    node: u64,
    desc: &PanelStackHeaderWidget,
    rect: Rect,
    control: ControlState,
    title_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2 + title_glyphs.len());
    let mut payloads = Vec::with_capacity(title_glyphs.len());
    let mut icons: Vec<IconDrawCommand> = Vec::with_capacity(2);

    let disabled = control.disabled;
    let hovered = !disabled && matches!(control.phase, PointerPhase::Hovered);
    let pressed = !disabled && (matches!(control.phase, PointerPhase::Pressed) || desc.dragging);

    let bg_token = if !desc.show_surface_bg {
        Token::NONE
    } else {
        match desc.variant {
            PanelStackVariant::Sidebar => {
                if disabled {
                    Token::NONE
                } else if pressed {
                    Token::PRESSED
                } else if hovered || control.selected {
                    Token::HOVER
                } else {
                    Token::NONE
                }
            }
            PanelStackVariant::Card => {
                if disabled {
                    if desc.show_card_chrome {
                        Token::CARD_BG
                    } else {
                        Token::NONE
                    }
                } else if pressed {
                    Token::CARD_BG_PRESSED
                } else if hovered || control.selected {
                    Token::CARD_BG_HOVER
                } else if desc.show_card_chrome {
                    Token::CARD_BG
                } else {
                    Token::NONE
                }
            }
        }
    };
    let border_token = if !desc.show_surface_bg {
        Token::NONE
    } else {
        match desc.variant {
            PanelStackVariant::Sidebar => {
                if desc.dragging && !disabled {
                    Token::ACCENT
                } else {
                    Token::NONE
                }
            }
            PanelStackVariant::Card => {
                if desc.dragging && !disabled {
                    Token::ACCENT
                } else if !desc.show_card_chrome {
                    Token::NONE
                } else if hovered || pressed {
                    Token::CARD_BORDER_HOVER
                } else {
                    Token::CARD_BORDER
                }
            }
        }
    };
    primitives.push(outlined(
        rect,
        PANEL_STACK_CORNER_RADIUS,
        bg_token,
        border_token,
        1.0,
        0.0,
        desc.z,
    ));

    let divider_rect = Rect::new(
        rect.origin.x,
        (rect.max().y - 1.0).max(rect.origin.y),
        rect.width(),
        1.0,
    );
    let divider_token =
        if matches!(desc.variant, PanelStackVariant::Sidebar) && desc.show_bottom_divider {
            Token::DIVIDER
        } else {
            Token::NONE
        };
    let mut divider_prim = surface(divider_rect, 0.0, divider_token, desc.z + 1);
    if divider_token == Token::NONE {
        divider_prim.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(divider_prim.depth_u16(), 0.0);
    }
    primitives.push(divider_prim);

    let pad_x = desc.density.horizontal_padding();
    let header_h = rect.height();
    let chevron_active = desc
        .chevron_active_override
        .unwrap_or(hovered || pressed || desc.dragging);
    let leading_chevron_width = match desc.chevron_placement {
        ChevronPlacement::Leading => {
            let chevron_x = rect.origin.x + pad_x;
            let chevron_rect = Rect::new(
                chevron_x,
                rect.origin.y + (header_h - PANEL_STACK_CHEVRON_SIZE) * 0.5,
                PANEL_STACK_CHEVRON_SIZE,
                PANEL_STACK_CHEVRON_SIZE,
            );
            let chevron_ink = if disabled {
                Token::TEXT_DISABLED
            } else if chevron_active {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            let chevron_opacity = compute_chevron_opacity(
                desc.collapsible,
                desc.expanded,
                desc.chevron_visibility,
                chevron_active,
            );
            let chevron_override = if desc.collapsible {
                IconMotionOverride::Profile(IconMotionProfile::QuarterTurn {
                    direction: RotationDirection::Clockwise,
                })
            } else {
                IconMotionOverride::Disabled
            };
            let chevron_binding = icon_motion_state_morph(
                0,
                Some(node),
                if desc.expanded { 1.0 } else { 0.0 },
                disabled || !desc.collapsible,
                chevron_override,
            );
            icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::ChevronRight),
                    chevron_rect,
                    PANEL_STACK_CHEVRON_SIZE,
                    IconRenderOptions::new(chevron_ink)
                        .with_opacity(chevron_opacity)
                        .with_disabled(disabled)
                        .with_z(desc.z + 2),
                )
                .with_motion_slot(chevron_binding),
            );
            PANEL_STACK_CHEVRON_SIZE + 6.0
        }
        ChevronPlacement::Trailing => 0.0,
    };

    if !matches!(desc.icon, WidgetIcon::None) {
        let icon_x = rect.origin.x + pad_x + leading_chevron_width;
        let icon_rect = Rect::new(
            icon_x,
            rect.origin.y + (header_h - PANEL_STACK_ICON_SIZE) * 0.5,
            PANEL_STACK_ICON_SIZE,
            PANEL_STACK_ICON_SIZE,
        );
        let icon_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        push_widget_icon_command_with_motion_and_opacity(
            &desc.icon,
            icon_rect,
            PANEL_STACK_ICON_SIZE,
            icon_ink,
            1.0,
            disabled,
            desc.z + 2,
            Some(icon_motion_disabled_m0(2, Some(node))),
            &mut icons,
        );
    }

    let title_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        match desc.title_style {
            PanelHeaderTitleStyle::Prominent => Token::TEXT_PRIMARY,
            PanelHeaderTitleStyle::Subtle => Token::TEXT_SECONDARY,
        }
    };
    if !title_glyphs.is_empty() {
        glyphs(
            title_glyphs,
            title_ink,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    let focus_visual = (control.focus_visible && !disabled)
        .then(|| FocusVisualSpec::standard(rect, PANEL_STACK_CORNER_RADIUS));

    let mut focus_node = FocusNode::new(FocusId::new(node)).with_enabled(!disabled);
    if desc.can_reorder() {
        focus_node = focus_node.with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);
    }

    let mut actions = A11yActions::single(A11yAction::Focus);
    actions.insert(A11yAction::Click);
    if desc.collapsible {
        if desc.expanded {
            actions.insert(A11yAction::Collapse);
        } else {
            actions.insert(A11yAction::Expand);
        }
    }
    let mut a11y = A11yNode::new(Role::Button, desc.title.clone(), rect)
        .with_focusable(!disabled)
        .disabled(disabled)
        .expanded(desc.expanded)
        .with_actions(actions);
    if let Some((pos, total)) = desc.position_in_set {
        a11y = a11y.with_position_in_set(pos, total);
    }

    let cursor = if disabled {
        CursorKind::Default
    } else if desc.dragging {
        CursorKind::Grabbing
    } else {
        CursorKind::Pointer
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: Some(HitRegion::ui(node, u32::from(desc.z), rect).with_cursor(cursor)),
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    out.focus_emits.push(FocusEmit::Node(focus_node));
    out
}

impl UiWidget for PanelStackHeaderWidget {
    type State = PanelStackHeaderState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let pad_x = self.density.horizontal_padding();
        let font_size = self.density.title_font_size();
        let text_w = text_ctx
            .measure_line(&self.title, font_size, self.title_font_weight())
            .x;
        let icon_w = if matches!(self.icon, WidgetIcon::None) {
            0.0
        } else {
            PANEL_STACK_ICON_SIZE + 6.0
        };
        let leading_chevron_w = match self.chevron_placement {
            ChevronPlacement::Leading => PANEL_STACK_CHEVRON_SIZE + 6.0,
            ChevronPlacement::Trailing => 0.0,
        };
        let total_w = pad_x * 2.0 + leading_chevron_w + icon_w + text_w;
        Vec2::new(total_w.max(96.0), self.density.header_height())
    }

    fn accepts_pointer_button(&self, button: PointerButton) -> bool {
        matches!(button, PointerButton::Left | PointerButton::Right)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { pos, button, .. } => match button {
                PointerButton::Left => {
                    state.pressed_origin = Some(*pos);
                    state.pressed_alt = ctx.modifiers.alt;
                    WidgetReduceOutcome::consumed()
                }
                PointerButton::Right => {
                    state.pending_action = Some(PanelStackHeaderAction::OpenContextMenu(*pos));
                    WidgetReduceOutcome::consumed()
                }
                _ => WidgetReduceOutcome::ignored(),
            },
            WidgetInputEvent::PointerUp { pos, button } => {
                if *button == PointerButton::Left && state.pressed_origin.take().is_some() {
                    let alt = state.pressed_alt;
                    state.pressed_alt = false;
                    if !rect.contains_point(*pos) || !self.collapsible {
                        return WidgetReduceOutcome::consumed();
                    }
                    state.pending_action = Some(if alt {
                        PanelStackHeaderAction::SoloOrInvert
                    } else {
                        PanelStackHeaderAction::Toggle
                    });
                    return WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(
                        !self.expanded,
                    ));
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Command { id, phase } => {
                if !matches!(*phase, TriggerPhase::Press | TriggerPhase::PressRepeat) {
                    return WidgetReduceOutcome::ignored();
                }
                match id.as_str() {
                    builtin_commands::NAV_CONFIRM => {
                        if *phase != TriggerPhase::Press {
                            return WidgetReduceOutcome::ignored();
                        }
                        if !self.collapsible {
                            return WidgetReduceOutcome::consumed();
                        }
                        state.pending_action = Some(if ctx.modifiers.alt {
                            PanelStackHeaderAction::SoloOrInvert
                        } else {
                            PanelStackHeaderAction::Toggle
                        });
                        WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(!self.expanded))
                    }
                    builtin_commands::NAV_CANCEL => {
                        if *phase != TriggerPhase::Press {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pressed_origin = None;
                        state.pressed_alt = false;
                        state.pending_action = Some(PanelStackHeaderAction::CancelDrag);
                        WidgetReduceOutcome::consumed()
                    }
                    builtin_commands::REORDER_MOVE_UP => {
                        if !self.can_reorder() {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pending_action =
                            Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Up));
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: ctx.active_sub_key.or(Some(ctx.host_key)),
                        })
                    }
                    builtin_commands::REORDER_MOVE_DOWN => {
                        if !self.can_reorder() {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pending_action =
                            Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Down));
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: ctx.active_sub_key.or(Some(ctx.host_key)),
                        })
                    }
                    builtin_commands::REORDER_MOVE_TOP => {
                        if !self.can_reorder() {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pending_action =
                            Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Top));
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: ctx.active_sub_key.or(Some(ctx.host_key)),
                        })
                    }
                    builtin_commands::REORDER_MOVE_BOTTOM => {
                        if !self.can_reorder() {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pending_action = Some(PanelStackHeaderAction::Reorder(
                            ReorderMoveDirection::Bottom,
                        ));
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: ctx.active_sub_key.or(Some(ctx.host_key)),
                        })
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            WidgetInputEvent::KeyDown(chord) => {
                if chord.ctrl || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                match chord.key {
                    KeyName::Named("Enter" | "Space") | KeyName::Char(' ') => {
                        if !self.collapsible {
                            return WidgetReduceOutcome::consumed();
                        }
                        let alt = chord.alt || ctx.modifiers.alt;
                        state.pending_action = Some(if alt {
                            PanelStackHeaderAction::SoloOrInvert
                        } else {
                            PanelStackHeaderAction::Toggle
                        });
                        WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(!self.expanded))
                    }
                    KeyName::Named("Escape") => {
                        state.pressed_origin = None;
                        state.pressed_alt = false;
                        state.pending_action = Some(PanelStackHeaderAction::CancelDrag);
                        WidgetReduceOutcome::consumed()
                    }
                    _ => WidgetReduceOutcome::ignored(),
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
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let pad_x = self.density.horizontal_padding();
        let icon_offset = if matches!(self.icon, WidgetIcon::None) {
            0.0
        } else {
            PANEL_STACK_ICON_SIZE + 6.0
        };
        let leading_chevron_offset = match self.chevron_placement {
            ChevronPlacement::Leading => PANEL_STACK_CHEVRON_SIZE + 6.0,
            ChevronPlacement::Trailing => 0.0,
        };
        let text_left = rect.origin.x + pad_x + leading_chevron_offset + icon_offset;
        let text_right = (rect.max().x - pad_x).max(text_left);
        let text_rect = Rect::new(
            text_left,
            rect.origin.y,
            (text_right - text_left).max(0.0),
            rect.height(),
        );
        let title_glyphs = text_ctx.shape_line_ellipsized(
            &self.title,
            text_rect,
            self.density.title_font_size(),
            self.title_font_weight(),
            AlignX::Left,
            AlignY::Middle,
        );
        emit_panel_stack_header(node, self, rect, control, &title_glyphs)
    }
}

#[must_use]
pub const fn compute_chevron_opacity(
    collapsible: bool,
    expanded: bool,
    visibility: ChevronVisibility,
    active: bool,
) -> f32 {
    if !collapsible {
        0.0
    } else {
        match visibility {
            ChevronVisibility::Always => 1.0,
            ChevronVisibility::OnHoverWhenExpanded => {
                if !expanded || active {
                    1.0
                } else {
                    0.0
                }
            }
            ChevronVisibility::OnHover => {
                if active {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackTrailingChevronWidget {
    pub title: String,
    pub expanded: bool,
    pub collapsible: bool,
    pub active: bool,
    pub chevron_visibility: ChevronVisibility,
    pub z: u16,
}

impl PanelStackTrailingChevronWidget {
    #[must_use]
    pub fn new(title: impl Into<String>, expanded: bool) -> Self {
        Self {
            title: title.into(),
            expanded,
            collapsible: true,
            active: false,
            chevron_visibility: ChevronVisibility::Always,
            z: 602,
        }
    }

    #[must_use]
    pub const fn with_collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    #[must_use]
    pub const fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    #[must_use]
    pub const fn with_chevron_visibility(mut self, visibility: ChevronVisibility) -> Self {
        self.chevron_visibility = visibility;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

#[must_use]
pub fn emit_panel_stack_trailing_chevron(
    node: u64,
    desc: &PanelStackTrailingChevronWidget,
    rect: Rect,
    control: ControlState,
) -> WidgetOutput {
    let disabled = control.disabled;
    let hovered = !disabled && matches!(control.phase, PointerPhase::Hovered);
    let pressed = !disabled && matches!(control.phase, PointerPhase::Pressed);
    let active = desc.active || hovered || pressed;
    let chevron_ink = if disabled {
        Token::TEXT_DISABLED
    } else if active {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    let chevron_opacity = compute_chevron_opacity(
        desc.collapsible,
        desc.expanded,
        desc.chevron_visibility,
        active,
    );
    let chevron_override = if desc.collapsible {
        IconMotionOverride::Profile(IconMotionProfile::QuarterTurn {
            direction: RotationDirection::Clockwise,
        })
    } else {
        IconMotionOverride::Disabled
    };
    let chevron_binding = icon_motion_state_morph(
        0,
        Some(node),
        if desc.expanded { 1.0 } else { 0.0 },
        disabled || !desc.collapsible,
        chevron_override,
    );
    let icons = vec![
        IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::ChevronRight),
            rect,
            PANEL_STACK_CHEVRON_SIZE,
            IconRenderOptions::new(chevron_ink)
                .with_opacity(chevron_opacity)
                .with_disabled(disabled)
                .with_z(desc.z),
        )
        .with_motion_slot(chevron_binding),
    ];

    let mut actions = A11yActions::single(A11yAction::Click);
    if desc.collapsible {
        if desc.expanded {
            actions.insert(A11yAction::Collapse);
        } else {
            actions.insert(A11yAction::Expand);
        }
    }
    let a11y = A11yNode::new(Role::Button, desc.title.clone(), rect)
        .with_focusable(false)
        .disabled(disabled)
        .expanded(desc.expanded)
        .with_actions(actions);

    let cursor = if disabled || !desc.collapsible {
        CursorKind::Default
    } else {
        CursorKind::Pointer
    };

    WidgetOutput {
        icons,
        hit: Some(HitRegion::ui(node, u32::from(desc.z), rect).with_cursor(cursor)),
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

impl UiWidget for PanelStackTrailingChevronWidget {
    type State = PanelStackHeaderState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(PANEL_STACK_CHEVRON_SIZE, PANEL_STACK_CHEVRON_SIZE)
    }

    fn accepts_pointer_button(&self, button: PointerButton) -> bool {
        matches!(button, PointerButton::Left | PointerButton::Right)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { pos, button, .. } => match button {
                PointerButton::Left => {
                    state.pressed_origin = Some(*pos);
                    state.pressed_alt = ctx.modifiers.alt;
                    WidgetReduceOutcome::consumed()
                }
                PointerButton::Right => {
                    state.pending_action = Some(PanelStackHeaderAction::OpenContextMenu(*pos));
                    WidgetReduceOutcome::consumed()
                }
                _ => WidgetReduceOutcome::ignored(),
            },
            WidgetInputEvent::PointerUp { pos, button } => {
                if *button == PointerButton::Left && state.pressed_origin.take().is_some() {
                    let alt = state.pressed_alt;
                    state.pressed_alt = false;
                    if !rect.contains_point(*pos) || !self.collapsible {
                        return WidgetReduceOutcome::consumed();
                    }
                    state.pending_action = Some(if alt {
                        PanelStackHeaderAction::SoloOrInvert
                    } else {
                        PanelStackHeaderAction::Toggle
                    });
                    return WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(
                        !self.expanded,
                    ));
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        emit_panel_stack_trailing_chevron(node, self, rect, control)
    }
}

#[must_use]
pub fn parse_panel_reorder_command(id: &str) -> Option<ReorderMoveDirection> {
    match id {
        builtin_commands::REORDER_MOVE_UP => Some(ReorderMoveDirection::Up),
        builtin_commands::REORDER_MOVE_DOWN => Some(ReorderMoveDirection::Down),
        builtin_commands::REORDER_MOVE_TOP => Some(ReorderMoveDirection::Top),
        builtin_commands::REORDER_MOVE_BOTTOM => Some(ReorderMoveDirection::Bottom),
        _ => None,
    }
}

#[must_use]
pub const fn is_panel_stack_dragging(state: &PanelStackState) -> bool {
    matches!(state.drag.phase(), DragPhase::Dragging)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reorder::REORDER_DRAG_THRESHOLD_DP;
    use unbound_input::{CommandId, KeyChord};

    fn sample_items() -> Vec<PanelStackItem> {
        vec![
            PanelStackItem::new("outline", "Outline").with_sizing(PanelSizing::flex()),
            PanelStackItem::new("properties", "Properties"),
            PanelStackItem::new("layers", "Layers").with_default_expanded(false),
        ]
    }

    #[test]
    fn regular_toggle_and_anchored_panel_exclusion() {
        let mut items = sample_items();
        items.push(
            PanelStackItem::new("pinned", "Pinned Summary")
                .with_collapsible(false)
                .with_draggable(false),
        );
        let mut state = PanelStackState::new();
        state.sync_items(&items);
        assert!(!state.is_dirty());
        assert_eq!(state.revision(), 0);
        assert!(state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(!state.is_expanded(&items[2]));
        assert!(state.is_expanded(&items[3]));

        assert!(!state.toggle_panel("pinned", &items));
        assert!(state.is_expanded(&items[3]));
        assert!(!state.is_dirty());

        assert!(state.toggle_panel("outline", &items));
        assert!(!state.is_expanded(&items[0]));
        assert!(state.is_dirty());
        assert_eq!(state.revision(), 1);
    }

    #[test]
    fn alt_click_solo_and_strict_invert_with_anchored_panel() {
        let mut items = sample_items();
        items.push(PanelStackItem::new("pinned", "Pinned").with_collapsible(false));
        let mut state = PanelStackState::new();
        state.sync_items(&items);

        assert!(state.solo_or_invert_toggle("outline", &items));
        assert!(state.is_expanded(&items[0]));
        assert!(!state.is_expanded(&items[1]));
        assert!(!state.is_expanded(&items[2]));
        assert!(state.is_expanded(&items[3]));

        assert!(state.solo_or_invert_toggle("outline", &items));
        assert!(!state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(state.is_expanded(&items[2]));
        assert!(state.is_expanded(&items[3]));
    }

    #[test]
    fn alt_click_single_collapsible_degenerates_to_regular_toggle() {
        let items = vec![
            PanelStackItem::new("only", "Only Collapsible"),
            PanelStackItem::new("pinned", "Pinned").with_collapsible(false),
        ];
        let mut state = PanelStackState::new();
        state.sync_items(&items);

        assert!(state.solo_or_invert_toggle("only", &items));
        assert!(!state.is_expanded(&items[0]));
        assert!(state.solo_or_invert_toggle("only", &items));
        assert!(state.is_expanded(&items[0]));
    }

    #[test]
    fn exclusive_mode_bidirectional_coupling() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        state.sync_items(&items);

        assert!(state.set_exclusive_mode(true, Some("properties"), &items));
        assert!(state.exclusive_mode);
        assert!(!state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(!state.is_expanded(&items[2]));

        assert!(state.solo_or_invert_toggle("properties", &items));
        assert!(!state.exclusive_mode);
        assert!(state.is_expanded(&items[0]));
        assert!(!state.is_expanded(&items[1]));
        assert!(state.is_expanded(&items[2]));

        assert!(state.set_exclusive_mode(true, Some("layers"), &items));
        assert!(state.exclusive_mode);
        assert!(state.expand_all(&items));
        assert!(!state.exclusive_mode);
        assert!(state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(state.is_expanded(&items[2]));
    }

    #[test]
    fn drag_threshold_prevents_accidental_alt_click_and_esc_cancels_cleanly() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        state.sync_items(&items);
        let rects = vec![
            ("outline".to_owned(), Rect::new(0.0, 0.0, 240.0, 100.0)),
            ("properties".to_owned(), Rect::new(0.0, 100.0, 240.0, 100.0)),
            ("layers".to_owned(), Rect::new(0.0, 200.0, 240.0, 100.0)),
        ];

        let alt_mods = PointerModifiers {
            alt: true,
            ..PointerModifiers::NONE
        };
        assert!(state.begin_header_press("outline", Vec2::new(10.0, 10.0), alt_mods, true, &items));
        assert_eq!(
            state.update_header_drag(
                Vec2::new(10.0, 10.0 + REORDER_DRAG_THRESHOLD_DP + 2.0),
                &rects
            ),
            DragUpdate::StartedDragging
        );
        assert!(!state.is_dirty());
        assert_eq!(state.revision(), 0);

        let _ = state.update_header_drag(Vec2::new(10.0, 280.0), &rects);
        let outcome = state.finish_header_pointer_up(&items);
        assert_eq!(
            outcome,
            PanelStackPointerOutcome::Dropped {
                source_id: "outline".to_owned(),
                reordered: true,
            }
        );
        assert_eq!(
            state.ordered_ids(&items),
            vec!["properties", "layers", "outline"]
        );
        assert!(state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(!state.is_expanded(&items[2]));
        assert!(state.is_dirty());
        let rev_after_drop = state.revision();
        state.clear_dirty();

        assert!(state.begin_header_press(
            "layers",
            Vec2::new(10.0, 120.0),
            PointerModifiers::NONE,
            true,
            &items,
        ));
        let _ = state.update_header_drag(Vec2::new(10.0, 10.0), &rects);
        assert!(is_panel_stack_dragging(&state));
        assert!(state.cancel_drag());
        assert!(!is_panel_stack_dragging(&state));
        assert!(!state.is_dirty());
        assert_eq!(state.revision(), rev_after_drop);
        assert_eq!(
            state.ordered_ids(&items),
            vec!["properties", "layers", "outline"]
        );
    }

    #[test]
    fn reduced_motion_snaps_immediately_and_sleeps_at_zero_fps() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        state.sync_items(&items);
        state.toggle_panel("outline", &items);

        let reduced = MotionPolicy::reduced();
        let tick = state.tick_with_policy(0.016, reduced, &items);
        assert!(!tick.keep_animating);
        assert_eq!(state.progress(&items[0]), 0.0);
        assert!(!state.should_build_body(&items[0]));

        let idle_tick = state.tick_with_policy(0.016, reduced, &items);
        assert_eq!(idle_tick, WidgetTickOutcome::IDLE);
    }

    #[test]
    fn header_widget_handles_commands_alt_enter_and_context_menu() {
        let header = PanelStackHeaderWidget::new("outline", "Outline", true);
        let mut h_state = PanelStackHeaderState::default();
        let rect = Rect::new(0.0, 0.0, 240.0, 32.0);
        let ctx = WidgetReduceCtx::new(42);

        let cmd = WidgetInputEvent::Command {
            id: CommandId::new(builtin_commands::REORDER_MOVE_DOWN),
            phase: TriggerPhase::Press,
        };
        let out = header.reduce(&mut h_state, rect, &cmd, &ctx);
        assert!(out.is_consumed());
        assert_eq!(
            h_state.take_action(),
            Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Down))
        );

        let alt_enter = WidgetInputEvent::KeyDown(KeyChord {
            key: KeyName::Named("Enter"),
            ctrl: false,
            shift: false,
            alt: true,
            meta: false,
        });
        let out = header.reduce(&mut h_state, rect, &alt_enter, &ctx);
        assert!(out.is_consumed());
        assert_eq!(
            h_state.take_action(),
            Some(PanelStackHeaderAction::SoloOrInvert)
        );

        let right_down = WidgetInputEvent::PointerDown {
            pos: Vec2::new(20.0, 12.0),
            button: PointerButton::Right,
            click_count: 1,
            shift: false,
        };
        let out = header.reduce(&mut h_state, rect, &right_down, &ctx);
        assert!(out.is_consumed());
        assert_eq!(
            h_state.take_action(),
            Some(PanelStackHeaderAction::OpenContextMenu(Vec2::new(
                20.0, 12.0
            )))
        );
    }

    #[test]
    fn drag_clamps_above_first_and_below_last_panel_bounds() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        let rects = vec![
            ("outline".to_owned(), Rect::new(0.0, 40.0, 240.0, 80.0)),
            ("properties".to_owned(), Rect::new(0.0, 120.0, 240.0, 80.0)),
            ("layers".to_owned(), Rect::new(0.0, 200.0, 240.0, 80.0)),
        ];

        assert!(state.begin_header_press_at(
            "outline",
            Vec2::new(10.0, 50.0),
            PointerModifiers::default(),
            true,
            &items,
            100,
        ));
        let _ = state.update_header_drag_at(Vec2::new(10.0, 360.0), &rects, 150);
        let drop_bottom = state
            .drag
            .drop_target()
            .expect("pointer below last panel should clamp to last panel After");
        assert_eq!(drop_bottom.target_id, "layers");
        assert_eq!(drop_bottom.placement, DropPlacement::After);
        assert_eq!(
            state.finish_header_pointer_up_at(&items, 420),
            PanelStackPointerOutcome::Dropped {
                source_id: "outline".to_owned(),
                reordered: true,
            }
        );
        assert_eq!(
            state.ordered_ids(&items),
            vec!["properties", "layers", "outline"]
        );

        let rects_after = vec![
            ("properties".to_owned(), Rect::new(0.0, 40.0, 240.0, 80.0)),
            ("layers".to_owned(), Rect::new(0.0, 120.0, 240.0, 80.0)),
            ("outline".to_owned(), Rect::new(0.0, 200.0, 240.0, 80.0)),
        ];
        assert!(state.begin_header_press_at(
            "outline",
            Vec2::new(10.0, 210.0),
            PointerModifiers::default(),
            true,
            &items,
            500,
        ));
        let _ = state.update_header_drag_at(Vec2::new(10.0, 5.0), &rects_after, 550);
        let drop_top = state
            .drag
            .drop_target()
            .expect("pointer above first panel should clamp to first panel Before");
        assert_eq!(drop_top.target_id, "properties");
        assert_eq!(drop_top.placement, DropPlacement::Before);
        assert_eq!(
            state.finish_header_pointer_up_at(&items, 820),
            PanelStackPointerOutcome::Dropped {
                source_id: "outline".to_owned(),
                reordered: true,
            }
        );
        assert_eq!(
            state.ordered_ids(&items),
            vec!["outline", "properties", "layers"]
        );
    }

    #[test]
    fn drag_guard_real_timestamps_reject_sub_intent_jitter_and_commit_after_dwell() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        let rects = vec![
            ("outline".to_owned(), Rect::new(0.0, 0.0, 240.0, 80.0)),
            ("properties".to_owned(), Rect::new(0.0, 80.0, 240.0, 80.0)),
            ("layers".to_owned(), Rect::new(0.0, 160.0, 240.0, 80.0)),
        ];

        assert!(state.begin_header_press_at(
            "outline",
            Vec2::new(10.0, 10.0),
            PointerModifiers::default(),
            true,
            &items,
            1_000,
        ));
        let _ = state.update_header_drag_at(Vec2::new(10.0, 220.0), &rects, 1_005);
        assert_eq!(
            state.finish_header_pointer_up_at(&items, 1_010),
            PanelStackPointerOutcome::Dropped {
                source_id: "outline".to_owned(),
                reordered: false,
            }
        );
        assert_eq!(
            state.ordered_ids(&items),
            vec!["outline", "properties", "layers"]
        );
        assert!(!state.is_dirty());
    }

    #[test]
    fn panel_stack_context_menu_footer_respects_allow_reorder_and_parses_keycaps() {
        use unbound_input::{KeyCapTokenIr, MouseButton};

        let labels = PanelStackLabels::default();
        let ctx_reorder = PanelStackMenuContext {
            target_panel_id: "outline".to_owned(),
            is_expanded: true,
            exclusive_mode: false,
            has_custom_order: false,
            allow_reorder: true,
        };
        let footer_full = build_panel_stack_context_menu_footer(&ctx_reorder, &labels);
        assert!(footer_full.is_active());
        assert_eq!(
            footer_full.shortcut_popover_title.as_deref(),
            Some(labels.shortcut_popover_title.as_str())
        );
        assert_eq!(
            footer_full.effective_shortcut_popover_description(),
            Some(labels.shortcut_popover_description.as_str())
        );
        assert_eq!(
            footer_full.shortcut_trigger_accessible_name.as_deref(),
            Some(labels.shortcut_trigger_accessible_name.as_str())
        );
        assert_eq!(footer_full.shortcuts.len(), 4);

        let solo_spec = footer_full.shortcuts[0]
            .display_spec()
            .expect("Alt+Left Click spec");
        assert_eq!(solo_spec.branches.len(), 1);
        assert_eq!(solo_spec.branches[0].steps.len(), 1);
        assert_eq!(
            solo_spec.branches[0].steps[0].tokens,
            vec![
                KeyCapTokenIr::Keyboard("Alt".to_owned()),
                KeyCapTokenIr::Mouse {
                    button: MouseButton::Left,
                    action_label: None,
                },
            ]
        );

        let toggle_spec = footer_full.shortcuts[1]
            .display_spec()
            .expect("Enter / Space spec");
        assert_eq!(toggle_spec.branches.len(), 2);
        assert_eq!(
            toggle_spec.branches[0].steps[0].tokens,
            vec![KeyCapTokenIr::Keyboard("Enter".to_owned())]
        );
        assert_eq!(
            toggle_spec.branches[1].steps[0].tokens,
            vec![KeyCapTokenIr::Keyboard("Space".to_owned())]
        );

        assert_eq!(footer_full.shortcuts[2].label, labels.shortcut_drag_reorder);
        let drag_spec = footer_full.shortcuts[2]
            .display_spec()
            .expect("mouse-left:Drag spec");
        assert_eq!(drag_spec.branches.len(), 1);
        assert_eq!(drag_spec.branches[0].steps.len(), 1);
        assert_eq!(
            drag_spec.branches[0].steps[0].tokens,
            vec![KeyCapTokenIr::Mouse {
                button: MouseButton::Left,
                action_label: Some("Drag".to_owned()),
            }]
        );

        let reorder_spec = footer_full.shortcuts[3]
            .display_spec()
            .expect("Alt+Up / Alt+Down spec");
        assert_eq!(reorder_spec.branches.len(), 2);
        assert_eq!(
            reorder_spec.branches[0].steps[0].tokens,
            vec![
                KeyCapTokenIr::Keyboard("Alt".to_owned()),
                KeyCapTokenIr::Keyboard("ArrowUp".to_owned()),
            ]
        );
        assert_eq!(
            reorder_spec.branches[1].steps[0].tokens,
            vec![
                KeyCapTokenIr::Keyboard("Alt".to_owned()),
                KeyCapTokenIr::Keyboard("ArrowDown".to_owned()),
            ]
        );

        let ctx_fixed = PanelStackMenuContext {
            allow_reorder: false,
            ..ctx_reorder
        };
        let footer_fixed = build_panel_stack_context_menu_footer(&ctx_fixed, &labels);
        assert_eq!(footer_fixed.shortcuts.len(), 2);

        let pop_desc = footer_full.to_shortcut_popover_desc(
            Rect::new(200.0, 200.0, 28.0, 28.0),
            Rect::new(0.0, 0.0, 800.0, 600.0),
        );
        assert_eq!(
            pop_desc.accessible_name,
            labels.shortcut_trigger_accessible_name
        );
    }

    #[test]
    fn flex_weights_sanitize_resize_and_reset() {
        let mut raw = BTreeMap::new();
        raw.insert("good".to_owned(), 2.5);
        raw.insert("zero".to_owned(), 0.0);
        raw.insert("neg".to_owned(), -1.5);
        raw.insert("nan".to_owned(), f32::NAN);
        raw.insert("inf".to_owned(), f32::INFINITY);

        let mut state = PanelStackState::from_persisted_with_weights(
            LinearOrderOverlay::new(),
            BTreeMap::new(),
            false,
            &raw,
        );
        assert!(!state.is_dirty());
        assert_eq!(state.flex_weights.len(), 1);
        assert_eq!(state.effective_flex_weight("good", 1.0), 2.5);
        assert_eq!(state.effective_flex_weight("zero", 1.25), 1.25);
        assert_eq!(state.effective_flex_weight("neg", 1.5), 1.5);

        assert!(!state.set_flex_weight("bad", 0.0));
        assert!(!state.set_flex_weight("bad", f32::NAN));
        assert!(!state.is_dirty());

        let changed = state.resize_flex_pair("a", "b", 100.0, 200.0, 72.0, 120.0, 50.0, 1.0, 2.0);
        assert!(changed);
        assert!(state.is_dirty());
        let wa = state.effective_flex_weight("a", 1.0);
        let wb = state.effective_flex_weight("b", 2.0);
        assert!((wa - 1.5).abs() < 1e-4, "expected wa=1.5, got {wa}");
        assert!((wb - 1.5).abs() < 1e-4, "expected wb=1.5, got {wb}");
        assert!(((wa + wb) - 3.0).abs() < 1e-4);

        state.clear_dirty();
        let clamped = state.resize_flex_pair("a", "b", 100.0, 200.0, 72.0, 120.0, 150.0, 1.0, 2.0);
        assert!(clamped);
        let wa_c = state.effective_flex_weight("a", 1.0);
        let wb_c = state.effective_flex_weight("b", 2.0);
        assert!((wa_c - 1.8).abs() < 1e-4, "expected wa=1.8, got {wa_c}");
        assert!((wb_c - 1.2).abs() < 1e-4, "expected wb=1.2, got {wb_c}");

        state.clear_dirty();
        assert!(state.reset_flex_weight_pair("a", "b"));
        assert!(state.is_dirty());
        assert_eq!(state.effective_flex_weight("a", 1.0), 1.0);
        assert_eq!(state.effective_flex_weight("b", 2.0), 2.0);
    }

    #[test]
    fn fast_collapse_animation_converges_within_200ms_and_hidden_header_forces_expanded() {
        let items = vec![
            PanelStackItem::new("volumes", "磁盘与卷")
                .with_default_expanded(false)
                .with_header_visibility(PanelHeaderVisibility::Hidden),
            PanelStackItem::new("nav", "导航").with_default_expanded(false),
        ];
        let mut state = PanelStackState::new();
        assert!(state.is_expanded(&items[0]));
        assert!(!state.is_expanded(&items[1]));

        assert!(state.toggle_panel("nav", &items));
        let mut still_running = true;
        for _ in 0..12 {
            still_running = state
                .tick_with_policy(1.0 / 60.0, MotionPolicy::normal(), &items)
                .keep_animating;
        }
        assert!(
            !still_running,
            "expected fast collapse animation to settle within ~200ms"
        );
        assert_eq!(state.progress(&items[1]), 1.0);
    }

    #[test]
    fn subtle_title_style_uses_regular_weight_and_secondary_text_token() {
        let subtle = PanelStackHeaderWidget::new("favorites", "收藏夹", true)
            .with_title_style(PanelHeaderTitleStyle::Subtle);
        assert_eq!(subtle.title_style, PanelHeaderTitleStyle::Subtle);
        let prominent = PanelStackHeaderWidget::new("favorites", "收藏夹", true);
        assert_eq!(prominent.title_style, PanelHeaderTitleStyle::Prominent);
    }

    #[test]
    fn header_visibility_forces_visible_when_empty_or_collapsed() {
        let hidden_non_empty = PanelStackItem::new("volumes", "磁盘")
            .with_header_visibility(PanelHeaderVisibility::Hidden)
            .with_content_empty(false);
        assert!(hidden_non_empty.is_header_hidden(true));
        assert!(!hidden_non_empty.is_header_hidden(false));
        assert!(hidden_non_empty.forces_expanded());

        let hidden_empty = PanelStackItem::new("volumes", "磁盘")
            .with_header_visibility(PanelHeaderVisibility::Hidden)
            .with_content_empty(true);
        assert!(!hidden_empty.is_header_hidden(true));
        assert!(!hidden_empty.is_header_hidden(false));
        assert!(!hidden_empty.forces_expanded());

        let hover_non_empty = PanelStackItem::new("favorites", "收藏夹")
            .with_header_visibility(PanelHeaderVisibility::HoverOnly)
            .with_content_empty(false);
        assert!(hover_non_empty.is_header_hover_hidden(true, false, false, false));
        assert!(!hover_non_empty.is_header_hover_hidden(true, true, false, false));
        assert!(!hover_non_empty.is_header_hover_hidden(true, false, true, false));
        assert!(!hover_non_empty.is_header_hover_hidden(true, false, false, true));
        assert!(!hover_non_empty.is_header_hover_hidden(false, false, false, false));

        let hover_empty = PanelStackItem::new("favorites", "收藏夹")
            .with_header_visibility(PanelHeaderVisibility::HoverOnly)
            .with_content_empty(true);
        assert!(!hover_empty.is_header_hover_hidden(true, false, false, false));
    }

    #[test]
    fn resize_flex_pair_clamped_enforces_min_floor_and_content_max_cap() {
        let mut state = PanelStackState::new();
        let changed = state.resize_flex_pair_clamped(
            "volumes",
            "nav",
            100.0,
            200.0,
            48.0,
            96.0,
            Some(120.0),
            None,
            80.0,
            1.0,
            2.0,
        );
        assert!(changed);
        let w_vol = state.effective_flex_weight("volumes", 1.0);
        let w_nav = state.effective_flex_weight("nav", 2.0);
        assert!((w_vol - 1.2).abs() < 1e-4, "expected w_vol=1.2, got {w_vol}");
        assert!((w_nav - 1.8).abs() < 1e-4, "expected w_nav=1.8, got {w_nav}");

        let item_capped = PanelStackItem::new("volumes", "磁盘")
            .with_sizing(PanelSizing::flex_weighted(1.0, 48.0))
            .with_cap_flex_to_content(true);
        assert_eq!(item_capped.effective_flex_max_height(Some(112.0)), Some(112.0));

        let item_explicit = item_capped.with_max_content_height(Some(96.0));
        assert_eq!(item_explicit.effective_flex_max_height(Some(112.0)), Some(96.0));
    }
}
