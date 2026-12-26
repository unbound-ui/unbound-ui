
use accesskit::Role;
use rustc_hash::FxHashSet;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{PrimType, SubElement};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CommandId, CommandRegistry, CursorKind, HitRegion, KeyChord, KeyName, KeymapOverrides,
    PointerButton, PointerEvent, Shape, ShortcutDisplaySpec, builtin_commands,
    commands::builtin_contexts, parse_shortcut_str,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::overlay::{
    FixedRowVirtualWindow, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{glyphs, instance, outlined, surface};
use crate::reorder::{
    DragFinish, DropPlacement, LinearDropPosition, LinearOrderOverlay, LinearReconciledNode,
    MAX_USER_NODES_PER_CONTAINER, PersistedReorderLayout, REORDER_INSERTION_LINE_THICKNESS_DP,
    ReorderAxis, ReorderDragSession, ReorderDropTarget, ReorderMoveDirection,
    compute_drop_placement_in_rect, derive_disambiguated_keys, reconcile_linear,
    sanitize_linear_overlay,
};
use crate::scroll::PersistKey;
use crate::shell::{
    WidgetIcon, icon_motion_action, push_widget_icon_command, push_widget_icon_command_with_motion,
    widget_icon_motion_action,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_anim::{EnterDelayToken, IconMotionOverride};

pub const TOOLBAR_BUTTON: f32 = 32.0;

pub const TOOLBAR_HEIGHT: f32 = 48.0;

pub const TOOLBAR_HEIGHT_COMPACT: f32 = 40.0;

pub const TOOLBAR_SEPARATOR: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarItemKind {
    Button,
    Toggle,
    Separator,
    Spacer,
    Label,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarItem {
    pub id: u64,
    pub kind: ToolbarItemKind,
    pub label: String,
    pub icon: WidgetIcon,
    pub pinned_right: bool,
    pub custom_width: Option<f32>,
    pub tooltip_shortcut: Option<ShortcutDisplaySpec>,
    pub shortcut_command: Option<CommandId>,
    pub persist_id: Option<String>,
    pub icon_motion: IconMotionOverride,
}

impl ToolbarItem {
    #[must_use]
    pub fn button(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            kind: ToolbarItemKind::Button,
            label: label.into(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
        }
    }

    #[must_use]
    pub fn toggle(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            kind: ToolbarItemKind::Toggle,
            label: label.into(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
        }
    }

    #[must_use]
    pub fn separator() -> Self {
        Self {
            id: 0,
            kind: ToolbarItemKind::Separator,
            label: String::new(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
        }
    }

    #[must_use]
    pub fn spacer() -> Self {
        Self {
            id: 0,
            kind: ToolbarItemKind::Spacer,
            label: String::new(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
        }
    }

    #[must_use]
    pub fn label(text: impl Into<String>) -> Self {
        Self {
            id: 0,
            kind: ToolbarItemKind::Label,
            label: text.into(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    #[must_use]
    pub const fn with_icon_motion(mut self, icon_motion: IconMotionOverride) -> Self {
        self.icon_motion = icon_motion;
        self
    }

    #[must_use]
    pub fn pinned_right(mut self) -> Self {
        self.pinned_right = true;
        self
    }

    #[must_use]
    pub fn with_pinned_right(mut self, pinned: bool) -> Self {
        self.pinned_right = pinned;
        self
    }

    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.custom_width = Some(width.max(0.0));
        self
    }

    #[must_use]
    pub fn with_tooltip_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        self.tooltip_shortcut = (!shortcut.is_empty()).then_some(shortcut);
        self
    }

    #[must_use]
    pub fn with_tooltip_shortcut_opt(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.tooltip_shortcut = shortcut.filter(|spec| !spec.is_empty());
        self
    }

    #[must_use]
    pub fn with_tooltip_shortcut_str(self, raw: &str) -> Self {
        self.with_tooltip_shortcut_opt(parse_shortcut_str(raw).ok())
    }

    #[must_use]
    pub fn with_shortcut_command(mut self, command_id: impl Into<CommandId>) -> Self {
        self.shortcut_command = Some(command_id.into());
        self
    }

    #[must_use]
    pub fn with_persist_id(mut self, id: impl Into<String>) -> Self {
        let raw = id.into();
        self.persist_id = (!raw.is_empty()).then_some(raw);
        self
    }

    #[must_use]
    pub fn resolved_tooltip_shortcut(
        &self,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
    ) -> Option<ShortcutDisplaySpec> {
        if let Some(cmd_id) = &self.shortcut_command {
            return registry.display_spec_for(cmd_id, overrides);
        }
        self.tooltip_shortcut
            .clone()
            .filter(|spec| !spec.is_empty())
    }

    #[must_use]
    pub fn interactive(&self) -> bool {
        matches!(self.kind, ToolbarItemKind::Button | ToolbarItemKind::Toggle)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarDesc {
    pub rect: Rect,
    pub items: Vec<ToolbarItem>,
    pub button_size: Vec2,
    pub gap: f32,
    pub z: u16,
    pub viewport: Option<Rect>,
    pub allow_reorder: bool,
    pub persist_key: Option<PersistKey>,
}

impl ToolbarDesc {
    #[must_use]
    pub fn new(rect: Rect, items: Vec<ToolbarItem>) -> Self {
        Self {
            rect,
            items,
            button_size: Vec2::new(TOOLBAR_BUTTON, rect.size.y.min(TOOLBAR_BUTTON)),
            gap: 4.0,
            z: 680,
            viewport: None,
            allow_reorder: true,
            persist_key: None,
        }
    }

    #[must_use]
    pub const fn with_allow_reorder(mut self, allow: bool) -> Self {
        self.allow_reorder = allow;
        self
    }

    #[must_use]
    pub fn with_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.persist_key = Some(key.into());
        self
    }

    #[must_use]
    pub fn resolved_main_item_keys(&self) -> Vec<(usize, String)> {
        let mut source_indices = Vec::new();
        let mut fallbacks = Vec::new();
        for (idx, item) in self.items.iter().enumerate() {
            if item.pinned_right {
                continue;
            }
            source_indices.push(idx);
            let fallback = if item.id != 0 {
                format!("item:{}", item.id)
            } else {
                match item.kind {
                    ToolbarItemKind::Separator => "sep".to_owned(),
                    ToolbarItemKind::Spacer => "spacer".to_owned(),
                    ToolbarItemKind::Label => format!("label:{}", item.label),
                    ToolbarItemKind::Button | ToolbarItemKind::Toggle => {
                        format!("item:{}", item.label)
                    }
                }
            };
            fallbacks.push(fallback);
        }
        let keys = derive_disambiguated_keys(source_indices.iter().zip(fallbacks.iter()).map(
            |(&idx, fb)| {
                let explicit = self.items[idx].persist_id.as_deref();
                (explicit, fb.as_str())
            },
        ));
        source_indices.into_iter().zip(keys).collect()
    }

    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    #[must_use]
    pub fn item_width(&self, item: &ToolbarItem) -> f32 {
        if let Some(w) = item.custom_width {
            return w.max(0.0);
        }
        match item.kind {
            ToolbarItemKind::Button | ToolbarItemKind::Toggle => self.button_size.x,
            ToolbarItemKind::Separator => TOOLBAR_SEPARATOR,
            ToolbarItemKind::Spacer => 0.0,
            ToolbarItemKind::Label => item.label.chars().count() as f32 * 8.0 + 8.0,
        }
    }

    #[must_use]
    pub fn layout(&self) -> ToolbarLayout {
        if self.items.iter().any(|item| item.pinned_right) {
            return self.layout_with_pinned_right();
        }
        let available = self.rect.size.x;
        let count = self.items.len();
        let mut widths: Vec<f32> = self
            .items
            .iter()
            .map(|item| self.item_width(item))
            .collect();
        let spacers = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.kind == ToolbarItemKind::Spacer)
            .count();
        let gaps = count.saturating_sub(1) as f32 * self.gap;
        let fixed: f32 = widths.iter().sum::<f32>() + gaps;

        let overflow = fixed > available && count > 0;
        let visible_count = if overflow {
            let mut used = self.button_size.x + self.gap;
            let mut visible = 0;
            for width in &widths {
                if used + width + self.gap > available {
                    break;
                }
                used += *width + self.gap;
                visible += 1;
            }
            visible
        } else {
            count
        };

        if spacers > 0 && visible_count > 0 {
            let visible_gaps = visible_count.saturating_sub(1) as f32 * self.gap;
            let visible_fixed: f32 = widths.iter().take(visible_count).sum::<f32>() + visible_gaps;
            let overflow_width = if overflow {
                self.button_size.x + self.gap
            } else {
                0.0
            };
            let leftover = (available - visible_fixed - overflow_width).max(0.0);
            let visible_spacers = self
                .items
                .iter()
                .take(visible_count)
                .filter(|item| item.kind == ToolbarItemKind::Spacer)
                .count();
            if visible_spacers > 0 {
                let each = leftover / visible_spacers as f32;
                for (index, item) in self.items.iter().take(visible_count).enumerate() {
                    if item.kind == ToolbarItemKind::Spacer {
                        widths[index] = each;
                    }
                }
            }
        }

        let mut rects = vec![None; count];
        let mut x = self.rect.origin.x;
        let button_height = self.button_size.y.min(self.rect.size.y);
        for index in 0..visible_count.min(count) {
            let width = widths[index];
            let (y, height) = if self.items[index].interactive() {
                (
                    self.rect.origin.y + (self.rect.size.y - button_height) * 0.5,
                    button_height,
                )
            } else {
                (self.rect.origin.y, self.rect.size.y)
            };
            rects[index] = Some(Rect::new(x, y, width, height));
            x += width + self.gap;
        }
        let overflow = overflow.then(|| {
            Rect::new(
                self.rect.max().x - self.button_size.x,
                self.rect.origin.y + (self.rect.size.y - button_height) * 0.5,
                self.button_size.x,
                button_height,
            )
        });
        let hidden = (visible_count..count).collect();
        ToolbarLayout {
            rects,
            overflow,
            hidden,
        }
    }

    fn layout_with_pinned_right(&self) -> ToolbarLayout {
        let available = self.rect.size.x.max(0.0);
        let count = self.items.len();
        let mut widths: Vec<f32> = self
            .items
            .iter()
            .map(|item| self.item_width(item))
            .collect();

        let left_indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.pinned_right)
            .map(|(idx, _)| idx)
            .collect();
        let pinned_indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.pinned_right)
            .map(|(idx, _)| idx)
            .collect();

        let pinned_gaps = pinned_indices.len().saturating_sub(1) as f32 * self.gap;
        let pinned_w: f32 = pinned_indices.iter().map(|&i| widths[i]).sum::<f32>() + pinned_gaps;

        let zone_gap = if !left_indices.is_empty() && !pinned_indices.is_empty() {
            self.gap
        } else {
            0.0
        };
        let left_budget = (available - pinned_w - zone_gap).max(0.0);
        let left_gaps = left_indices.len().saturating_sub(1) as f32 * self.gap;
        let left_fixed: f32 = left_indices.iter().map(|&i| widths[i]).sum::<f32>() + left_gaps;

        let overflow_needed = left_fixed > left_budget && !left_indices.is_empty();
        let mut visible_left = Vec::with_capacity(left_indices.len());
        let mut hidden = Vec::new();

        if overflow_needed {
            let overflow_slot = self.button_size.x + self.gap;
            let visible_budget = (left_budget - overflow_slot).max(0.0);
            let mut used = 0.0_f32;
            let mut stopped = false;
            for &idx in &left_indices {
                if self.items[idx].kind == ToolbarItemKind::Spacer {
                    continue;
                }
                let w = widths[idx];
                let extra_gap = if visible_left.is_empty() {
                    0.0
                } else {
                    self.gap
                };
                if !stopped && used + extra_gap + w <= visible_budget + 1e-3 {
                    used += extra_gap + w;
                    visible_left.push(idx);
                } else {
                    stopped = true;
                    hidden.push(idx);
                }
            }
        } else {
            visible_left.extend_from_slice(&left_indices);
            let visible_spacers = visible_left
                .iter()
                .filter(|&&i| self.items[i].kind == ToolbarItemKind::Spacer)
                .count();
            if visible_spacers > 0 {
                let leftover = (left_budget - left_fixed).max(0.0);
                let each = leftover / visible_spacers as f32;
                for &idx in &visible_left {
                    if self.items[idx].kind == ToolbarItemKind::Spacer {
                        widths[idx] = each;
                    }
                }
            }
        }

        let mut rects = vec![None; count];
        let button_height = self.button_size.y.min(self.rect.size.y);
        let item_rect = |x: f32, width: f32, item: &ToolbarItem| -> Rect {
            if item.interactive() {
                Rect::new(
                    x,
                    self.rect.origin.y + (self.rect.size.y - button_height) * 0.5,
                    width,
                    button_height,
                )
            } else {
                Rect::new(x, self.rect.origin.y, width, self.rect.size.y)
            }
        };

        let mut x = self.rect.origin.x;
        for &idx in &visible_left {
            let w = widths[idx];
            rects[idx] = Some(item_rect(x, w, &self.items[idx]));
            x += w + self.gap;
        }

        let pinned_start_x = (self.rect.max().x - pinned_w).max(self.rect.origin.x);
        let overflow = overflow_needed.then(|| {
            let max_ov_x = if pinned_indices.is_empty() {
                self.rect.max().x - self.button_size.x
            } else {
                pinned_start_x - self.gap - self.button_size.x
            };
            let ov_x = x.min(max_ov_x).max(self.rect.origin.x);
            Rect::new(
                ov_x,
                self.rect.origin.y + (self.rect.size.y - button_height) * 0.5,
                self.button_size.x,
                button_height,
            )
        });

        let mut px = pinned_start_x;
        for &idx in &pinned_indices {
            let w = widths[idx];
            rects[idx] = Some(item_rect(px, w, &self.items[idx]));
            px += w + self.gap;
        }

        ToolbarLayout {
            rects,
            overflow,
            hidden,
        }
    }
}

const OVERFLOW_MENU_PADDING: f32 = 4.0;
const OVERFLOW_MENU_ROW_HEIGHT: f32 = 32.0;
const OVERFLOW_MENU_MIN_WIDTH: f32 = 140.0;
const OVERFLOW_MENU_CHAR_WIDTH: f32 = 8.0;
const OVERFLOW_MENU_HORIZONTAL_PAD: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarOverflowMenuItem {
    pub index: usize,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarOverflowMenuLayout {
    pub popup_rect: Rect,
    pub item_rects: Vec<ToolbarOverflowMenuItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarLayout {
    pub rects: Vec<Option<Rect>>,
    pub overflow: Option<Rect>,
    pub hidden: Vec<usize>,
}

impl ToolbarLayout {
    #[must_use]
    pub fn overflow_menu_layout(&self, desc: &ToolbarDesc) -> Option<ToolbarOverflowMenuLayout> {
        let ov_r = self.overflow?;
        let interactive_hidden: Vec<usize> = self
            .hidden
            .iter()
            .copied()
            .filter(|&idx| desc.items.get(idx).is_some_and(ToolbarItem::interactive))
            .collect();
        if interactive_hidden.is_empty() {
            return None;
        }
        let menu_w = interactive_hidden
            .iter()
            .filter_map(|&idx| desc.items.get(idx))
            .map(|it| {
                (it.label.chars().count() as f32 * OVERFLOW_MENU_CHAR_WIDTH
                    + OVERFLOW_MENU_HORIZONTAL_PAD)
                    .max(OVERFLOW_MENU_MIN_WIDTH)
            })
            .fold(OVERFLOW_MENU_MIN_WIDTH, f32::max)
            .min(desc.rect.size.x.max(OVERFLOW_MENU_MIN_WIDTH));
        let menu_h = interactive_hidden.len() as f32 * OVERFLOW_MENU_ROW_HEIGHT
            + OVERFLOW_MENU_PADDING * 2.0;
        let min_h = (OVERFLOW_MENU_ROW_HEIGHT * 3.0 + OVERFLOW_MENU_PADDING * 2.0).min(menu_h);
        let viewport = desc.viewport.unwrap_or_else(|| {
            Rect::new(
                desc.rect.origin.x,
                0.0,
                desc.rect.size.x.max(menu_w + TOOLTIP_VIEWPORT_MARGIN * 2.0),
                crate::DEFAULT_VIEWPORT
                    .1
                    .max(desc.rect.max().y + menu_h + TOOLTIP_VIEWPORT_MARGIN * 2.0),
            )
        });
        let placed = place_adaptive_popup(
            ov_r,
            Vec2::new(menu_w, menu_h),
            Vec2::new(menu_w.min(OVERFLOW_MENU_MIN_WIDTH), min_h),
            viewport,
            Placement::BottomEnd,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        let popup_rect = placed.rect;
        let row_w = (popup_rect.width() - OVERFLOW_MENU_PADDING * 2.0).max(16.0);
        let item_rects = interactive_hidden
            .into_iter()
            .enumerate()
            .map(|(row_idx, index)| ToolbarOverflowMenuItem {
                index,
                rect: Rect::new(
                    popup_rect.origin.x + OVERFLOW_MENU_PADDING,
                    popup_rect.origin.y
                        + OVERFLOW_MENU_PADDING
                        + row_idx as f32 * OVERFLOW_MENU_ROW_HEIGHT,
                    row_w,
                    OVERFLOW_MENU_ROW_HEIGHT - 2.0,
                ),
            })
            .collect();
        Some(ToolbarOverflowMenuLayout {
            popup_rect,
            item_rects,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarEvent {
    ItemClicked {
        id: u64,
    },
    ItemReordered {
        item_index: usize,
        from_visual_index: usize,
        to_visual_index: usize,
    },
    OverflowToggled {
        open: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarState {
    pub toggles: FxHashSet<u64>,
    pub overflow_open: bool,
    pub overflow_scroll_y: f32,
    pub focused_item_index: Option<usize>,
    #[doc(hidden)]
    pub reorder_overlay: Option<LinearOrderOverlay>,
    #[doc(hidden)]
    pub reorder_drag: ReorderDragSession,
    #[doc(hidden)]
    pub pressed_pinned_item: Option<usize>,
    #[doc(hidden)]
    pub persisted_reorder_dirty: bool,
    #[doc(hidden)]
    pub persisted_reorder_revision: u64,
    #[doc(hidden)]
    pub events: Vec<ToolbarEvent>,
}

impl Default for ToolbarState {
    fn default() -> Self {
        Self {
            toggles: FxHashSet::default(),
            overflow_open: false,
            overflow_scroll_y: 0.0,
            focused_item_index: None,
            reorder_overlay: None,
            reorder_drag: ReorderDragSession::new(ReorderAxis::Horizontal),
            pressed_pinned_item: None,
            persisted_reorder_dirty: false,
            persisted_reorder_revision: 0,
            events: Vec::new(),
        }
    }
}

impl ToolbarState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn drain_events(&mut self) -> Vec<ToolbarEvent> {
        std::mem::take(&mut self.events)
    }

    #[must_use]
    pub const fn is_reordering(&self) -> bool {
        self.reorder_drag.is_dragging()
    }

    #[must_use]
    pub const fn reorder_drop_target(&self) -> Option<&ReorderDropTarget> {
        self.reorder_drag.drop_target()
    }

    pub fn set_focused_item(&mut self, item_index: Option<usize>) {
        self.focused_item_index = item_index;
    }

    #[must_use]
    pub const fn focused_item(&self) -> Option<usize> {
        self.focused_item_index
    }

    #[must_use]
    pub fn projected_main_item_indices(&self, desc: &ToolbarDesc) -> Vec<usize> {
        let main_keys = desc.resolved_main_item_keys();
        let Some(overlay) = &self.reorder_overlay else {
            return main_keys.into_iter().map(|(idx, _)| idx).collect();
        };
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let reconciled = reconcile_linear(&key_strs, overlay, MAX_USER_NODES_PER_CONTAINER);
        let mut indices = Vec::with_capacity(main_keys.len());
        for node in reconciled.projected {
            if let LinearReconciledNode::Item(key) = node
                && let Some((src_idx, _)) = main_keys.iter().find(|(_, k)| k == &key)
            {
                indices.push(*src_idx);
            }
        }
        indices
    }

    #[must_use]
    pub fn projected_desc(&self, desc: &ToolbarDesc) -> ToolbarDesc {
        let Some(overlay) = &self.reorder_overlay else {
            return desc.clone();
        };
        let main_keys = desc.resolved_main_item_keys();
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let reconciled = reconcile_linear(&key_strs, overlay, MAX_USER_NODES_PER_CONTAINER);
        let mut items = Vec::with_capacity(desc.items.len());
        for node in reconciled.projected {
            match node {
                LinearReconciledNode::Item(key) => {
                    if let Some((src_idx, _)) = main_keys.iter().find(|(_, k)| k == &key)
                        && let Some(item) = desc.items.get(*src_idx)
                    {
                        items.push(item.clone());
                    }
                }
                LinearReconciledNode::UserSeparator { id } => {
                    items.push(ToolbarItem::separator().with_persist_id(id));
                }
            }
        }
        for item in &desc.items {
            if item.pinned_right {
                items.push(item.clone());
            }
        }
        ToolbarDesc {
            items,
            ..desc.clone()
        }
    }

    pub fn hydrate_reorder_layout(&mut self, layout: &PersistedReorderLayout) -> bool {
        let PersistedReorderLayout::Linear(overlay) = layout else {
            return false;
        };
        self.reorder_overlay = Some(sanitize_linear_overlay(
            overlay,
            MAX_USER_NODES_PER_CONTAINER,
        ));
        self.reorder_drag.cancel();
        true
    }

    #[must_use]
    pub fn export_reorder_layout(&self, desc: &ToolbarDesc) -> Option<PersistedReorderLayout> {
        let overlay = self.reorder_overlay.as_ref()?;
        let main_keys = desc.resolved_main_item_keys();
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let reconciled = reconcile_linear(&key_strs, overlay, MAX_USER_NODES_PER_CONTAINER);
        Some(PersistedReorderLayout::Linear(reconciled.export_overlay))
    }

    pub fn reset_reorder_layout(&mut self, desc: &ToolbarDesc) -> bool {
        self.reorder_drag.cancel();
        let changed = self.reorder_overlay.take().is_some();
        if changed && desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        changed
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

    pub fn cancel_reorder_drag(&mut self) -> bool {
        let cancelled = self.reorder_drag.cancel();
        self.pressed_pinned_item = None;
        cancelled
    }

    fn mark_persisted_reorder_dirty(&mut self) {
        self.persisted_reorder_dirty = true;
        self.persisted_reorder_revision = self.persisted_reorder_revision.saturating_add(1);
    }

    #[must_use]
    pub fn is_on(&self, id: u64) -> bool {
        self.toggles.contains(&id)
    }

    pub fn toggle(&mut self, id: u64) -> bool {
        if self.toggles.contains(&id) {
            self.toggles.remove(&id);
            false
        } else {
            self.toggles.insert(id);
            true
        }
    }

    pub fn toggle_overflow(&mut self) -> bool {
        self.overflow_open = !self.overflow_open;
        self.overflow_scroll_y = 0.0;
        self.overflow_open
    }

    pub fn handle_wheel(&mut self, desc: &ToolbarDesc, delta_y: f32) -> bool {
        if !self.overflow_open || !delta_y.is_finite() {
            return false;
        }
        let layout = desc.layout();
        let Some(menu) = layout.overflow_menu_layout(desc) else {
            return false;
        };
        let list_vp_h = (menu.popup_rect.height() - OVERFLOW_MENU_PADDING * 2.0).max(0.0);
        let total_h = (menu.item_rects.len().max(1) as f32) * OVERFLOW_MENU_ROW_HEIGHT;
        let max_scroll = (total_h - list_vp_h).max(0.0);
        let current = if self.overflow_scroll_y.is_finite() {
            self.overflow_scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let next = (current + delta_y).clamp(0.0, max_scroll);
        if (next - self.overflow_scroll_y).abs() > f32::EPSILON {
            self.overflow_scroll_y = next;
            true
        } else {
            false
        }
    }

    pub fn sync_overflow_scroll(&mut self, desc: &ToolbarDesc, scroll_y: f32) {
        let layout = desc.layout();
        let Some(menu) = layout.overflow_menu_layout(desc) else {
            self.overflow_scroll_y = 0.0;
            return;
        };
        let list_vp_h = (menu.popup_rect.height() - OVERFLOW_MENU_PADDING * 2.0).max(0.0);
        let total_h = (menu.item_rects.len().max(1) as f32) * OVERFLOW_MENU_ROW_HEIGHT;
        let max_scroll = (total_h - list_vp_h).max(0.0);
        self.overflow_scroll_y = if scroll_y.is_finite() {
            scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
    }

    pub fn handle_click(&mut self, desc: &ToolbarDesc, point: Vec2) -> Option<u64> {
        let layout = desc.layout();
        if self.overflow_open {
            if let Some(menu) = layout.overflow_menu_layout(desc) {
                let list_viewport = Rect::new(
                    menu.popup_rect.origin.x + OVERFLOW_MENU_PADDING,
                    menu.popup_rect.origin.y + OVERFLOW_MENU_PADDING,
                    (menu.popup_rect.width() - OVERFLOW_MENU_PADDING * 2.0).max(0.0),
                    (menu.popup_rect.height() - OVERFLOW_MENU_PADDING * 2.0).max(0.0),
                );
                let vwin = FixedRowVirtualWindow::new(
                    list_viewport,
                    OVERFLOW_MENU_ROW_HEIGHT,
                    menu.item_rects.len(),
                    self.overflow_scroll_y,
                );
                if list_viewport.contains_point(point) {
                    for row_idx in vwin.visible_range() {
                        let Some(entry) = menu.item_rects.get(row_idx) else {
                            continue;
                        };
                        let row_rect = vwin.row_rect_with_height(
                            row_idx,
                            (OVERFLOW_MENU_ROW_HEIGHT - 2.0).max(1.0),
                        );
                        if row_rect.contains_point(point) {
                            if let Some(item) = desc.items.get(entry.index) {
                                if item.kind == ToolbarItemKind::Toggle {
                                    self.toggle(item.id);
                                }
                                self.overflow_open = false;
                                self.overflow_scroll_y = 0.0;
                                return Some(item.id);
                            }
                        }
                    }
                }
            }
        }
        if layout.overflow.is_some_and(|r| r.contains_point(point)) {
            self.toggle_overflow();
            return None;
        }
        for (idx, rect_opt) in layout.rects.iter().enumerate() {
            if let Some(r) = rect_opt {
                if r.contains_point(point) {
                    if let Some(item) = desc.items.get(idx) {
                        if item.interactive() {
                            if item.kind == ToolbarItemKind::Toggle {
                                self.toggle(item.id);
                            }
                            self.overflow_open = false;
                            return Some(item.id);
                        }
                    }
                }
            }
        }
        self.overflow_open = false;
        None
    }

    pub fn handle_pointer_event(&mut self, desc: &ToolbarDesc, event: PointerEvent, now_ms: u64) -> bool {
        match event {
            PointerEvent::Down {
                position,
                button: PointerButton::Left,
                ..
            } => {
                let projected = self.projected_desc(desc);
                let layout = projected.layout();

                if layout.overflow.is_some_and(|r| r.contains_point(position)) {
                    self.reorder_drag.cancel();
                    self.pressed_pinned_item = None;
                    let open = self.toggle_overflow();
                    self.events.push(ToolbarEvent::OverflowToggled { open });
                    return true;
                }

                if let Some((src_idx, key, pinned_right)) =
                    self.hit_test_projected_item(desc, &projected, &layout, position)
                {
                    self.overflow_open = false;
                    self.focused_item_index = Some(src_idx);
                    if pinned_right || !desc.allow_reorder {
                        self.reorder_drag.cancel();
                        self.pressed_pinned_item = Some(src_idx);
                        return true;
                    }
                    self.pressed_pinned_item = None;
                    self.reorder_drag.begin_press_at(key, position, now_ms);
                    return true;
                }

                self.reorder_drag.cancel();
                self.pressed_pinned_item = None;
                self.overflow_open = false;
                false
            }
            PointerEvent::Move { position, .. }
            | PointerEvent::DragStart { position, .. }
            | PointerEvent::Drag { position, .. } => {
                if desc.allow_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    let _ = self.reorder_drag.update_pointer_at(position, now_ms);
                    if self.reorder_drag.is_dragging() {
                        let target = self.compute_main_zone_drop_target(desc, position);
                        self.reorder_drag.set_drop_target(target);
                    }
                    return true;
                }
                false
            }
            PointerEvent::Up {
                position,
                button: PointerButton::Left,
                ..
            } => {
                let projected = self.projected_desc(desc);
                let layout = projected.layout();

                if let Some(pinned_src_idx) = self.pressed_pinned_item.take() {
                    if let Some((hit_idx, _, _)) =
                        self.hit_test_projected_item(desc, &projected, &layout, position)
                        && hit_idx == pinned_src_idx
                        && let Some(item) = desc.items.get(pinned_src_idx)
                        && item.interactive()
                    {
                        if item.kind == ToolbarItemKind::Toggle {
                            self.toggle(item.id);
                        }
                        self.events.push(ToolbarEvent::ItemClicked { id: item.id });
                        return true;
                    }
                    return false;
                }

                if desc.allow_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    match self.reorder_drag.finish_pointer_up_at(now_ms) {
                        DragFinish::Click { item_id } => {
                            let main_keys = desc.resolved_main_item_keys();
                            if let Some((src_idx, _)) =
                                main_keys.iter().find(|(_, k)| k == &item_id)
                                && let Some(item) = desc.items.get(*src_idx)
                                && item.interactive()
                            {
                                if item.kind == ToolbarItemKind::Toggle {
                                    self.toggle(item.id);
                                }
                                self.events.push(ToolbarEvent::ItemClicked { id: item.id });
                                return true;
                            }
                            return false;
                        }
                        DragFinish::Drop { source_id, target } => {
                            if let Some(drop_target) = target {
                                let linear_pos = match drop_target.placement {
                                    DropPlacement::Before => LinearDropPosition::Before,
                                    DropPlacement::After | DropPlacement::IntoGroup => {
                                        LinearDropPosition::After
                                    }
                                };
                                self.commit_reorder_move(
                                    desc,
                                    &source_id,
                                    &drop_target.target_id,
                                    linear_pos,
                                );
                            }
                            return true;
                        }
                        DragFinish::None => return false,
                    }
                }
                false
            }
            PointerEvent::CaptureLost { .. } => {
                let had_pinned = self.pressed_pinned_item.take().is_some();
                let had_drag = self.reorder_drag.cancel();
                had_pinned || had_drag
            }
            _ => false,
        }
    }

    pub fn handle_reorder_command(&mut self, desc: &ToolbarDesc, command_id: &str) -> bool {
        if !desc.allow_reorder {
            return false;
        }
        let direction = match command_id {
            builtin_commands::REORDER_MOVE_UP => ReorderMoveDirection::Up,
            builtin_commands::REORDER_MOVE_DOWN => ReorderMoveDirection::Down,
            builtin_commands::REORDER_MOVE_TOP => ReorderMoveDirection::Top,
            builtin_commands::REORDER_MOVE_BOTTOM => ReorderMoveDirection::Bottom,
            _ => return false,
        };
        self.reorder_focused_item(desc, direction)
    }

    pub fn handle_key_event(&mut self, desc: &ToolbarDesc, chord: &KeyChord) -> bool {
        if chord.key == KeyName::Named("Escape")
            && !chord.ctrl
            && !chord.alt
            && !chord.meta
            && !chord.shift
        {
            return self.cancel_reorder_drag();
        }
        if !desc.allow_reorder || !chord.ctrl || !chord.shift || chord.alt || chord.meta {
            return false;
        }
        let direction = match chord.key {
            KeyName::Named("ArrowLeft" | "ArrowUp") => ReorderMoveDirection::Up,
            KeyName::Named("ArrowRight" | "ArrowDown") => ReorderMoveDirection::Down,
            KeyName::Named("Home") => ReorderMoveDirection::Top,
            KeyName::Named("End") => ReorderMoveDirection::Bottom,
            _ => return false,
        };
        self.reorder_focused_item(desc, direction)
    }

    fn hit_test_projected_item(
        &self,
        desc: &ToolbarDesc,
        projected: &ToolbarDesc,
        layout: &ToolbarLayout,
        point: Vec2,
    ) -> Option<(usize, String, bool)> {
        let main_order = self.projected_main_item_indices(desc);
        let main_keys = desc.resolved_main_item_keys();
        let pinned_indices: Vec<usize> = desc
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.pinned_right)
            .map(|(idx, _)| idx)
            .collect();

        let mut main_cursor = 0usize;
        let mut pinned_cursor = 0usize;

        for (proj_idx, rect_opt) in layout.rects.iter().enumerate() {
            let Some(item) = projected.items.get(proj_idx) else {
                continue;
            };
            if item.pinned_right {
                let src_idx = pinned_indices.get(pinned_cursor).copied();
                pinned_cursor = pinned_cursor.saturating_add(1);
                if let (Some(r), Some(src)) = (rect_opt, src_idx)
                    && r.contains_point(point)
                {
                    return Some((src, String::new(), true));
                }
            } else {
                let is_user_sep = item.kind == ToolbarItemKind::Separator
                    && item
                        .persist_id
                        .as_deref()
                        .is_some_and(crate::reorder::is_user_separator_id);
                if is_user_sep {
                    continue;
                }
                let src_idx = main_order.get(main_cursor).copied();
                main_cursor = main_cursor.saturating_add(1);
                if let (Some(r), Some(src)) = (rect_opt, src_idx) {
                    if item.kind == ToolbarItemKind::Spacer {
                        continue;
                    }
                    let hit_rect = if desc.allow_reorder && item.kind == ToolbarItemKind::Separator
                    {
                        Rect::new(r.origin.x - 4.0, r.origin.y, r.size.x + 8.0, r.size.y)
                    } else {
                        *r
                    };
                    if hit_rect.contains_point(point)
                        && let Some((_, key)) = main_keys.iter().find(|(i, _)| *i == src)
                    {
                        return Some((src, key.clone(), false));
                    }
                }
            }
        }
        None
    }

    fn compute_main_zone_drop_target(
        &self,
        desc: &ToolbarDesc,
        position: Vec2,
    ) -> Option<ReorderDropTarget> {
        let projected = self.projected_desc(desc);
        let layout = projected.layout();
        let main_order = self.projected_main_item_indices(desc);
        let main_keys = desc.resolved_main_item_keys();

        let mut visible_main: Vec<(String, Rect)> = Vec::new();
        let mut main_cursor = 0usize;
        for (proj_idx, rect_opt) in layout.rects.iter().enumerate() {
            let Some(item) = projected.items.get(proj_idx) else {
                continue;
            };
            if item.pinned_right {
                continue;
            }
            let is_user_sep = item.kind == ToolbarItemKind::Separator
                && item
                    .persist_id
                    .as_deref()
                    .is_some_and(crate::reorder::is_user_separator_id);
            if is_user_sep {
                if let (Some(r), Some(id)) = (rect_opt, item.persist_id.as_ref()) {
                    visible_main.push((id.clone(), *r));
                }
                continue;
            }
            let src_idx = main_order.get(main_cursor).copied();
            main_cursor = main_cursor.saturating_add(1);
            if let (Some(r), Some(src)) = (rect_opt, src_idx)
                && item.kind != ToolbarItemKind::Spacer
                && let Some((_, key)) = main_keys.iter().find(|(i, _)| *i == src)
            {
                visible_main.push((key.clone(), *r));
            }
        }

        let (first_key, first_rect) = visible_main.first()?;
        let (last_key, last_rect) = visible_main.last()?;

        if position.x < first_rect.origin.x {
            return Some(ReorderDropTarget::new(
                first_key.clone(),
                DropPlacement::Before,
            ));
        }
        if position.x >= last_rect.max().x {
            return Some(ReorderDropTarget::new(
                last_key.clone(),
                DropPlacement::After,
            ));
        }
        for (key, rect) in &visible_main {
            let expanded = if rect.size.x < 8.0 {
                Rect::new(
                    rect.origin.x - 4.0,
                    rect.origin.y,
                    rect.size.x + 8.0,
                    rect.size.y,
                )
            } else {
                *rect
            };
            if position.x >= expanded.origin.x && position.x < expanded.max().x {
                let placement = compute_drop_placement_in_rect(
                    position,
                    expanded,
                    ReorderAxis::Horizontal,
                    false,
                );
                return Some(ReorderDropTarget::new(key.clone(), placement));
            }
        }
        let mut best: Option<(&str, Rect, f32)> = None;
        for (key, rect) in &visible_main {
            let center_x = rect.origin.x + rect.size.x * 0.5;
            let dist = (position.x - center_x).abs();
            if best.is_none_or(|(_, _, best_d)| dist < best_d) {
                best = Some((key.as_str(), *rect, dist));
            }
        }
        best.map(|(key, rect, _)| {
            let placement =
                compute_drop_placement_in_rect(position, rect, ReorderAxis::Horizontal, false);
            ReorderDropTarget::new(key.to_owned(), placement)
        })
    }

    fn commit_reorder_move(
        &mut self,
        desc: &ToolbarDesc,
        source_key: &str,
        target_key: &str,
        position: LinearDropPosition,
    ) -> bool {
        let main_keys = desc.resolved_main_item_keys();
        let Some((item_index, _)) = main_keys.iter().find(|(_, k)| k == source_key) else {
            return false;
        };
        let item_index = *item_index;
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let before_order = self.projected_main_item_indices(desc);
        let Some(from_visual_index) = before_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };

        let mut overlay = self
            .reorder_overlay
            .as_ref()
            .map(|ov| reconcile_linear(&key_strs, ov, MAX_USER_NODES_PER_CONTAINER).export_overlay)
            .unwrap_or_else(|| {
                LinearOrderOverlay::from_item_ids(main_keys.iter().map(|(_, k)| k.clone()))
            });

        if !overlay.move_node(source_key, target_key, position) {
            return false;
        }
        let after_reconciled = reconcile_linear(&key_strs, &overlay, MAX_USER_NODES_PER_CONTAINER);
        let after_order: Vec<usize> = after_reconciled
            .projected
            .iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(key) => {
                    main_keys.iter().find(|(_, k)| k == key).map(|(i, _)| *i)
                }
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect();
        if after_order == before_order {
            return false;
        }
        let Some(to_visual_index) = after_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };
        self.reorder_overlay = Some(after_reconciled.export_overlay);
        self.focused_item_index = Some(item_index);
        if desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        self.events.push(ToolbarEvent::ItemReordered {
            item_index,
            from_visual_index,
            to_visual_index,
        });
        true
    }

    fn reorder_focused_item(
        &mut self,
        desc: &ToolbarDesc,
        direction: ReorderMoveDirection,
    ) -> bool {
        let Some(item_index) = self
            .focused_item_index
            .filter(|&idx| desc.items.get(idx).is_some_and(|it| !it.pinned_right))
        else {
            return false;
        };
        let main_keys = desc.resolved_main_item_keys();
        let Some((_, source_key)) = main_keys.iter().find(|(i, _)| *i == item_index) else {
            return false;
        };
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let before_order = self.projected_main_item_indices(desc);
        let Some(from_visual_index) = before_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };

        let mut overlay = self
            .reorder_overlay
            .as_ref()
            .map(|ov| reconcile_linear(&key_strs, ov, MAX_USER_NODES_PER_CONTAINER).export_overlay)
            .unwrap_or_else(|| {
                LinearOrderOverlay::from_item_ids(main_keys.iter().map(|(_, k)| k.clone()))
            });

        if !overlay.reorder_step(source_key, direction) {
            return false;
        }
        let after_reconciled = reconcile_linear(&key_strs, &overlay, MAX_USER_NODES_PER_CONTAINER);
        let after_order: Vec<usize> = after_reconciled
            .projected
            .iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(key) => {
                    main_keys.iter().find(|(_, k)| k == key).map(|(i, _)| *i)
                }
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect();
        if after_order == before_order {
            return false;
        }
        let Some(to_visual_index) = after_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };
        self.reorder_overlay = Some(after_reconciled.export_overlay);
        self.focused_item_index = Some(item_index);
        if desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        self.events.push(ToolbarEvent::ItemReordered {
            item_index,
            from_visual_index,
            to_visual_index,
        });
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolbarTokens {
    pub bar: Token,
    pub border: Token,
    pub item: Token,
    pub item_hover: Token,
    pub item_on: Token,
    pub icon: Token,
    pub icon_on: Token,
    pub separator: Token,
    pub text: Token,
    pub focus_ring: Token,
}

impl ToolbarTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            bar: Token::HEADER_BG,
            border: Token::DIVIDER,
            item: Token::NONE,
            item_hover: Token::HOVER,
            item_on: Token::PRIMARY_SOFT,
            icon: Token::TEXT_SECONDARY,
            icon_on: Token::PRIMARY,
            separator: Token::DIVIDER,
            text: Token::TEXT_SECONDARY,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

#[must_use]
pub const fn toolbar_focus_scope(node: u64) -> unbound_input::FocusScope {
    unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
        .with_navigation(unbound_input::TabNavigationMode::Once)
        .with_roving(
            unbound_input::RovingPolicy::linear(unbound_input::RovingOrientation::Horizontal, true)
                .with_activation(unbound_input::RovingActivation::ManualActivate),
        )
}

#[must_use]
pub fn emit_toolbar(desc: &ToolbarDesc, tokens: ToolbarTokens) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2);
    primitives.push(crate::primitive::surface(
        desc.rect, 0.0, tokens.bar, desc.z,
    ));
    let line = Rect::new(
        desc.rect.origin.x,
        desc.rect.max().y - 1.0,
        desc.rect.size.x,
        1.0,
    );
    primitives.push(instance(
        line,
        [0.0; 4],
        tokens.border,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        desc.z,
    ));
    let hit = Some(
        HitRegion::new(0, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Default)
            .with_block_ancestor_hover(true),
    );
    WidgetOutput {
        primitives,
        hit,
        ..WidgetOutput::default()
    }
}

#[must_use]
pub fn render_toolbar_reorder_indicator(desc: &ToolbarDesc, state: &ToolbarState) -> WidgetOutput {
    if !desc.allow_reorder || !state.is_reordering() {
        return WidgetOutput::default();
    }
    let Some(drop_target) = state.reorder_drop_target() else {
        return WidgetOutput::default();
    };
    let projected = state.projected_desc(desc);
    let layout = projected.layout();
    let main_order = state.projected_main_item_indices(desc);
    let main_keys = desc.resolved_main_item_keys();

    let mut target_rect: Option<Rect> = None;
    let mut main_cursor = 0usize;
    for (proj_idx, rect_opt) in layout.rects.iter().enumerate() {
        let Some(item) = projected.items.get(proj_idx) else {
            continue;
        };
        if item.pinned_right {
            continue;
        }
        let is_user_sep = item.kind == ToolbarItemKind::Separator
            && item
                .persist_id
                .as_deref()
                .is_some_and(crate::reorder::is_user_separator_id);
        if is_user_sep {
            if item.persist_id.as_deref() == Some(drop_target.target_id.as_str()) {
                target_rect = *rect_opt;
                break;
            }
            continue;
        }
        let src_idx = main_order.get(main_cursor).copied();
        main_cursor = main_cursor.saturating_add(1);
        if let Some(src) = src_idx
            && main_keys
                .iter()
                .any(|(i, k)| *i == src && k == &drop_target.target_id)
        {
            target_rect = *rect_opt;
            break;
        }
    }

    let Some(rect) = target_rect else {
        return WidgetOutput::default();
    };
    let thickness = REORDER_INSERTION_LINE_THICKNESS_DP;
    let raw_x = match drop_target.placement {
        DropPlacement::Before => rect.origin.x,
        DropPlacement::After | DropPlacement::IntoGroup => rect.max().x - thickness,
    };
    let max_x = (desc.rect.max().x - thickness).max(desc.rect.origin.x);
    let line_x = raw_x.clamp(desc.rect.origin.x, max_x);
    let line_y = desc.rect.origin.y + 4.0;
    let line_h = (desc.rect.size.y - 8.0).max(2.0);
    WidgetOutput {
        primitives: vec![surface(
            Rect::new(line_x, line_y, thickness, line_h),
            0.0,
            Token::PRIMARY,
            desc.z.saturating_add(4),
        )],
        ..WidgetOutput::default()
    }
}

#[must_use]
pub fn emit_toolbar_item(
    desc: &ToolbarDesc,
    state: &ToolbarState,
    index: usize,
    rect: Rect,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: ToolbarTokens,
) -> WidgetOutput {
    let Some(item) = desc.items.get(index) else {
        return WidgetOutput::default();
    };
    match item.kind {
        ToolbarItemKind::Separator => {
            let x = rect.origin.x + rect.size.x * 0.5;
            let inset = rect.size.y * 0.18;
            let rule = Rect::new(x, rect.origin.y + inset, 1.0, rect.size.y - inset * 2.0);
            WidgetOutput {
                primitives: vec![instance(
                    rule,
                    [0.0; 4],
                    tokens.separator,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::Line,
                    SubElement::Content,
                    desc.z,
                )],
                ..WidgetOutput::default()
            }
        }
        ToolbarItemKind::Spacer => WidgetOutput::default(),
        ToolbarItemKind::Label => {
            let mut primitives = Vec::with_capacity(label.len());
            let mut payloads = Vec::with_capacity(label.len());
            glyphs(label, tokens.text, desc.z, &mut primitives, &mut payloads);
            WidgetOutput {
                primitives,
                payloads,
                hit: None,
                a11y: Some(A11yNode::new(Role::Label, item.label.clone(), rect)),
                focusable: false,
                ..Default::default()
            }
        }
        ToolbarItemKind::Button | ToolbarItemKind::Toggle => {
            let on = item.kind == ToolbarItemKind::Toggle && state.is_on(item.id);
            let disabled = control.disabled;
            let mut primitives = Vec::with_capacity(3 + label.len());
            let mut payloads = Vec::with_capacity(label.len());
            let mut icons = Vec::new();
            let fill = if on {
                tokens.item_on
            } else if control.phase == PointerPhase::Hovered {
                tokens.item_hover
            } else {
                tokens.item
            };
            let ink = if disabled {
                Token::TEXT_DISABLED
            } else if on {
                tokens.icon_on
            } else {
                tokens.icon
            };
            primitives.push(outlined(rect, 4.0, fill, Token::NONE, 0.0, 0.0, desc.z));
            if item.icon != WidgetIcon::None {
                let icon_size = 16.0_f32
                    .min(rect.width().max(0.0))
                    .min(rect.height().max(0.0));
                let icon_rect = if label.is_empty() {
                    rect
                } else {
                    Rect::new(
                        rect.origin.x + 8.0,
                        rect.origin.y + (rect.height() - icon_size) * 0.5,
                        icon_size,
                        icon_size,
                    )
                };
                let motion = widget_icon_motion_action(
                    &item.icon,
                    0,
                    None,
                    EnterDelayToken::Intent,
                    disabled,
                    on || control.selected,
                    item.icon_motion,
                );
                push_widget_icon_command_with_motion(
                    &item.icon,
                    icon_rect,
                    icon_size,
                    ink,
                    disabled,
                    desc.z.saturating_add(1),
                    motion,
                    &mut icons,
                );
            }
            glyphs(
                label,
                if on { tokens.icon_on } else { tokens.icon },
                desc.z,
                &mut primitives,
                &mut payloads,
            );
            let focus_visual =
                (control.focus_visible).then(|| crate::FocusVisualSpec::standard(rect, 4.0));

            let hit = (!disabled).then(|| {
                HitRegion::new(
                    item.id,
                    CONTROL_LAYER,
                    u32::from(desc.z.saturating_add(1)),
                    rect,
                )
                .with_shape(Shape::Rounded {
                    radii: [4.0; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
            });
            let mut a11y = A11yNode::new(Role::Button, item.label.clone(), rect)
                .clickable()
                .disabled(disabled);
            a11y.selected = on;

            let mut out = WidgetOutput {
                primitives,
                payloads,
                icons,
                hit,
                a11y: Some(a11y),
                focusable: !disabled,
                focus_visual,
                ..Default::default()
            };
            if !disabled {
                let mut fnode = unbound_input::FocusNode::new(unbound_input::FocusId::new(item.id))
                    .with_activation(unbound_input::ActivationPolicy::Button);
                if desc.allow_reorder && !item.pinned_right {
                    fnode = fnode.with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);
                }
                out.push_focus_node(fnode);
            }
            out
        }
    }
}

#[must_use]
pub fn emit_toolbar_overflow(
    node: u64,
    rect: Rect,
    control: ControlState,
    tokens: ToolbarTokens,
    z: u16,
) -> WidgetOutput {
    let disabled = control.disabled;
    let fill = if control.phase == PointerPhase::Hovered {
        Token::HOVER
    } else {
        tokens.item
    };
    let mut primitives = Vec::with_capacity(1);
    let mut icons = Vec::with_capacity(1);
    primitives.push(outlined(rect, 4.0, fill, Token::NONE, 0.0, 0.0, z));
    let more_src = IconSource::fluent(FluentIcon::MoreHorizontal);
    icons.push(
        IconDrawCommand::centered(
            more_src.clone(),
            rect,
            16.0,
            IconRenderOptions::new(tokens.icon)
                .with_disabled(disabled)
                .with_z(z.saturating_add(1)),
        )
        .with_motion_slot(icon_motion_action(
            0,
            &more_src,
            None,
            EnterDelayToken::Intent,
            disabled,
            control.selected,
            IconMotionOverride::Default,
        )),
    );
    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z.saturating_add(1)), rect)
            .with_shape(Shape::Rounded {
                radii: [4.0; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let mut out = WidgetOutput {
        primitives,
        icons,
        hit,
        a11y: Some(
            A11yNode::new(Role::Button, "More tools", rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    };
    if !disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
    }
    out
}

#[must_use]
pub fn emit_toolbar_overflow_menu(
    desc: &ToolbarDesc,
    layout: &ToolbarLayout,
    state: &ToolbarState,
    tokens: ToolbarTokens,
) -> WidgetOutput {
    if !state.overflow_open {
        return WidgetOutput::default();
    }
    let Some(menu) = layout.overflow_menu_layout(desc) else {
        return WidgetOutput::default();
    };
    let overlay_key = desc
        .items
        .first()
        .map_or(0x5442_4F56_0001, |item| item.id ^ 0x5442_4F56_0001);
    let chrome = crate::SurfaceChrome::overlay(menu.popup_rect, 0)
        .with_node(overlay_key)
        .with_radius(8.0)
        .with_elevation(crate::OverlayElevationTier::Menu);
    let mut overlay =
        crate::OverlaySurface::menu(overlay_key, menu.popup_rect).with_surface_chrome(chrome);
    overlay.hits.push(
        HitRegion::new(overlay_key, CONTROL_LAYER, 0, menu.popup_rect)
            .with_cursor(CursorKind::Default),
    );
    let list_viewport = Rect::new(
        menu.popup_rect.origin.x + OVERFLOW_MENU_PADDING,
        menu.popup_rect.origin.y + OVERFLOW_MENU_PADDING,
        (menu.popup_rect.width() - OVERFLOW_MENU_PADDING * 2.0).max(0.0),
        (menu.popup_rect.height() - OVERFLOW_MENU_PADDING * 2.0).max(0.0),
    );
    let vwin = FixedRowVirtualWindow::new(
        list_viewport,
        OVERFLOW_MENU_ROW_HEIGHT,
        menu.item_rects.len(),
        state.overflow_scroll_y,
    );
    let mut out = WidgetOutput::default();
    vwin.register_popup_ephemeral_scroll(overlay_key ^ 0x5343_524C, menu.popup_rect, &mut out);
    let clip_idx = vwin.push_viewport_clip(&mut overlay);
    let prim_start = overlay.primitives.len();
    let icon_start = overlay.icons.len();
    for row_idx in vwin.visible_range() {
        let Some(entry) = menu.item_rects.get(row_idx) else {
            continue;
        };
        let Some(item) = desc.items.get(entry.index) else {
            continue;
        };
        let row_rect =
            vwin.row_rect_with_height(row_idx, (OVERFLOW_MENU_ROW_HEIGHT - 2.0).max(1.0));
        if !vwin.is_row_visible(row_rect) {
            continue;
        }
        let on = item.kind == ToolbarItemKind::Toggle && state.is_on(item.id);
        let row_fill = if on { tokens.item_on } else { Token::NONE };
        overlay
            .primitives
            .push(outlined(row_rect, 4.0, row_fill, Token::NONE, 0.0, 0.0, 1));
        if item.icon != WidgetIcon::None {
            let icon_size = 16.0_f32
                .min(row_rect.width().max(0.0))
                .min(row_rect.height().max(0.0));
            let icon_rect = Rect::new(
                row_rect.origin.x + 8.0,
                row_rect.origin.y + (row_rect.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            );
            push_widget_icon_command(
                &item.icon,
                icon_rect,
                icon_size,
                if on { tokens.icon_on } else { tokens.icon },
                false,
                2,
                &mut overlay.icons,
            );
        }
        let mut a11y = A11yNode::new(Role::MenuItem, item.label.clone(), row_rect).clickable();
        a11y.selected = on;
        overlay.with_sub_control(
            item.id,
            HitRegion::new(item.id, CONTROL_LAYER, 1, row_rect)
                .with_shape(Shape::Rounded {
                    radii: [4.0; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
            a11y,
            false,
        );
    }
    for prim in &mut overlay.primitives[prim_start..] {
        prim.clip_idx = clip_idx;
    }
    for icon in &mut overlay.icons[icon_start..] {
        icon.clip_idx = clip_idx;
    }
    out.overlays.push(overlay);
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusAlign {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusSegment {
    pub id: u64,
    pub label: String,
    pub align: StatusAlign,
}

impl StatusSegment {
    #[must_use]
    pub fn left(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            align: StatusAlign::Left,
        }
    }

    #[must_use]
    pub fn right(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            align: StatusAlign::Right,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatusBarDesc {
    pub rect: Rect,
    pub segments: Vec<StatusSegment>,
    pub padding: f32,
    pub z: u16,
}

impl StatusBarDesc {
    #[must_use]
    pub fn new(rect: Rect, segments: Vec<StatusSegment>) -> Self {
        Self {
            rect,
            segments,
            padding: 10.0,
            z: 690,
        }
    }

    #[must_use]
    pub fn widths(&self) -> Vec<f32> {
        self.segments
            .iter()
            .map(|segment| segment.label.chars().count() as f32 * 7.0 + self.padding * 2.0)
            .collect()
    }

    #[must_use]
    pub fn layout(&self, widths: &[f32]) -> Vec<Option<Rect>> {
        let mut rects = vec![None; self.segments.len()];
        let mut left = self.rect.origin.x;
        let right_edge = self.rect.max().x;
        let mut right = right_edge;
        for (index, segment) in self.segments.iter().enumerate() {
            let width = widths.get(index).copied().unwrap_or(0.0);
            match segment.align {
                StatusAlign::Left => {
                    if left + width <= right {
                        rects[index] =
                            Some(Rect::new(left, self.rect.origin.y, width, self.rect.size.y));
                        left += width;
                    }
                }
                StatusAlign::Right => {
                    if right - width >= left {
                        right -= width;
                        rects[index] = Some(Rect::new(
                            right,
                            self.rect.origin.y,
                            width,
                            self.rect.size.y,
                        ));
                    }
                }
            }
        }
        rects
    }
}

#[must_use]
pub fn emit_status_bar(desc: &StatusBarDesc, tokens: ToolbarTokens) -> WidgetOutput {
    let primitives = vec![
        crate::primitive::surface(desc.rect, 0.0, tokens.bar, desc.z),
        instance(
            Rect::new(
                desc.rect.origin.x,
                desc.rect.origin.y,
                desc.rect.size.x,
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
        ),
    ];
    WidgetOutput {
        primitives,
        ..WidgetOutput::default()
    }
}

#[must_use]
pub fn emit_status_segment(
    desc: &StatusBarDesc,
    rect: Rect,
    segment: &StatusSegment,
    label: &[GlyphQuad],
    tokens: ToolbarTokens,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(label.len());
    let mut payloads = Vec::with_capacity(label.len());
    glyphs(label, tokens.text, desc.z, &mut primitives, &mut payloads);
    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(A11yNode::new(Role::Label, segment.label.clone(), rect)),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> ToolbarDesc {
        ToolbarDesc::new(
            Rect::new(0.0, 0.0, 300.0, 32.0),
            vec![
                ToolbarItem::button(1, "Bold"),
                ToolbarItem::toggle(2, "Italic"),
                ToolbarItem::separator(),
                ToolbarItem::button(3, "Link"),
            ],
        )
    }

    #[test]
    fn items_are_laid_out_left_to_right() {
        let desc = desc();
        let layout = desc.layout();
        assert!(layout.overflow.is_none());
        assert_eq!(layout.rects[0].expect("button").origin.x, 0.0);
        assert_eq!(layout.rects[1].expect("toggle").origin.x, 36.0);
        assert_eq!(layout.hidden.len(), 0);
    }

    #[test]
    fn a_narrow_toolbar_folds_its_tail_into_overflow() {
        let mut desc = desc();
        desc.rect.size.x = 100.0;
        let layout = desc.layout();
        assert!(layout.overflow.is_some());
        assert!(!layout.hidden.is_empty());
        let overflow = layout.overflow.expect("overflow");
        assert_eq!(overflow.max().x, 100.0);
        for rect in layout.rects.iter().flatten() {
            assert!(rect.max().x <= overflow.origin.x);
        }
    }

    #[test]
    fn a_spacer_absorbs_the_leftover_width() {
        let mut desc = desc();
        desc.items = vec![ToolbarItem::button(1, "A"), ToolbarItem::spacer()];
        let layout = desc.layout();
        let spacer = layout.rects[1].expect("spacer");
        assert!((spacer.size.x - (300.0 - 36.0)).abs() < 1e-3);
    }

    #[test]
    fn toggles_flip_and_are_remembered() {
        let mut state = ToolbarState::new();
        assert!(!state.is_on(2));
        assert!(state.toggle(2));
        assert!(state.is_on(2));
        assert!(!state.toggle(2));
        assert!(!state.is_on(2));
    }

    #[test]
    fn a_button_is_pickable_and_a_separator_is_not() {
        let desc = desc();
        let state = ToolbarState::new();
        let layout = desc.layout();
        let tokens = ToolbarTokens::standard();
        let button = emit_toolbar_item(
            &desc,
            &state,
            0,
            layout.rects[0].expect("button"),
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(button.hit.expect("pickable").node, 1);
        assert_eq!(button.a11y.expect("reachable").role, Role::Button);

        let separator = emit_toolbar_item(
            &desc,
            &state,
            2,
            layout.rects[2].expect("separator"),
            ControlState::default(),
            &[],
            tokens,
        );
        assert!(separator.hit.is_none());
        assert!(separator.a11y.is_none());
    }

    #[test]
    fn a_pressed_toggle_uses_the_on_tokens() {
        let desc = desc();
        let mut state = ToolbarState::new();
        state.toggle(2);
        let layout = desc.layout();
        let tokens = ToolbarTokens::standard();
        let output = emit_toolbar_item(
            &desc,
            &state,
            1,
            layout.rects[1].expect("toggle"),
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.item_on.raw() as u32
        );
        assert!(output.a11y.expect("reachable").selected);
    }

    #[test]
    fn the_overflow_button_is_pickable() {
        let output = emit_toolbar_overflow(
            99,
            Rect::new(0.0, 0.0, 30.0, 30.0),
            ControlState::default(),
            ToolbarTokens::standard(),
            10,
        );
        assert_eq!(output.hit.expect("pickable").node, 99);
        assert_eq!(output.a11y.expect("reachable").role, Role::Button);
    }

    #[test]
    fn status_segments_hug_their_edges() {
        let desc = StatusBarDesc::new(
            Rect::new(0.0, 0.0, 400.0, 22.0),
            vec![
                StatusSegment::left(1, "Ready"),
                StatusSegment::right(2, "UTF-8"),
                StatusSegment::right(3, "Ln 1"),
            ],
        );
        let widths = desc.widths();
        let rects = desc.layout(&widths);
        assert_eq!(rects[0].expect("left").origin.x, 0.0);
        assert_eq!(rects[1].expect("right").max().x, 400.0);
        assert_eq!(
            rects[2].expect("right").max().x,
            rects[1].expect("right").origin.x
        );
    }

    #[test]
    fn status_segments_never_overlap() {
        let mut desc = StatusBarDesc::new(
            Rect::new(0.0, 0.0, 60.0, 22.0),
            vec![
                StatusSegment::left(1, "Left side is long"),
                StatusSegment::right(2, "Right side is long too"),
            ],
        );
        desc.padding = 0.0;
        let rects = desc.layout(&desc.widths());
        assert!(
            rects.iter().any(Option::is_none)
                || rects[0].expect("left").max().x <= rects[1].expect("right").origin.x
        );
    }

    #[test]
    fn a_status_segment_is_a_label() {
        let desc = StatusBarDesc::new(Rect::new(0.0, 0.0, 400.0, 22.0), Vec::new());
        let segment = StatusSegment::left(1, "Ready");
        let rect = Rect::new(0.0, 0.0, 50.0, 22.0);
        let output = emit_status_segment(&desc, rect, &segment, &[], ToolbarTokens::standard());
        assert_eq!(output.a11y.expect("reachable").role, Role::Label);
        assert!(output.hit.is_none());
    }

    #[test]
    fn command_bar_44_48px_metrics_and_pinned_right_overflow_at_960_and_1600() {
        assert!((44.0..=48.0).contains(&TOOLBAR_HEIGHT));
        assert!((TOOLBAR_BUTTON - 32.0).abs() < f32::EPSILON);

        let items = vec![
            ToolbarItem::button(1, "New").with_width(88.0),
            ToolbarItem::separator(),
            ToolbarItem::button(2, "Cut").with_width(80.0),
            ToolbarItem::button(3, "Copy").with_width(80.0),
            ToolbarItem::button(4, "Paste").with_width(84.0),
            ToolbarItem::button(5, "Rename").with_width(92.0),
            ToolbarItem::button(6, "Share").with_width(84.0),
            ToolbarItem::button(7, "Delete").with_width(88.0),
            ToolbarItem::separator(),
            ToolbarItem::button(8, "Sort").with_width(88.0),
            ToolbarItem::button(9, "View").with_width(88.0),
            ToolbarItem::button(10, "Filter").with_width(88.0),
            ToolbarItem::button(11, "Properties").with_width(108.0),
            ToolbarItem::spacer(),
            ToolbarItem::toggle(100, "Details")
                .with_width(96.0)
                .pinned_right(),
            ToolbarItem::toggle(101, "Preview")
                .with_width(96.0)
                .pinned_right(),
        ];

        let wide_desc =
            ToolbarDesc::new(Rect::new(0.0, 0.0, 1600.0, TOOLBAR_HEIGHT), items.clone());
        assert!((4.0..=8.0).contains(&wide_desc.gap));
        let wide_layout = wide_desc.layout();
        assert!(wide_layout.overflow.is_none());
        assert!(wide_layout.hidden.is_empty());
        let p100_wide = wide_layout.rects[14].expect("pinned 100 at 1600");
        let p101_wide = wide_layout.rects[15].expect("pinned 101 at 1600");
        assert!((p101_wide.max().x - 1600.0).abs() < 1e-3);
        assert!(p100_wide.max().x <= p101_wide.origin.x);

        let narrow_desc = ToolbarDesc::new(Rect::new(0.0, 0.0, 960.0, TOOLBAR_HEIGHT), items);
        let narrow_layout = narrow_desc.layout();
        let ov_r = narrow_layout.overflow.expect("overflow button at 960");
        assert!(!narrow_layout.hidden.is_empty());
        let p100 = narrow_layout.rects[14].expect("pinned 100 at 960");
        let p101 = narrow_layout.rects[15].expect("pinned 101 at 960");
        assert!(p100.origin.x >= 0.0);
        assert!(p101.max().x <= 960.0 + 1e-3);
        assert!(ov_r.max().x <= p100.origin.x + 1e-3);
        for (idx, r_opt) in narrow_layout.rects.iter().enumerate() {
            if idx < 14 {
                if let Some(r) = r_opt {
                    assert!(
                        r.max().x <= ov_r.origin.x + 1e-3,
                        "visible middle item {idx} overlaps overflow button"
                    );
                }
            }
        }

        let mut state = ToolbarState::new();
        assert_eq!(state.handle_click(&narrow_desc, ov_r.center()), None);
        assert!(state.overflow_open);
        let menu = narrow_layout
            .overflow_menu_layout(&narrow_desc)
            .expect("overflow menu layout");
        assert!(menu.popup_rect.max().x <= 960.0 + 1e-3);
        let menu_out = emit_toolbar_overflow_menu(
            &narrow_desc,
            &narrow_layout,
            &state,
            ToolbarTokens::standard(),
        );
        assert_eq!(menu_out.overlays.len(), 1);
        assert!(!menu_out.overlays[0].primitives.is_empty());
        assert_eq!(menu_out.overlays[0].hits.len(), menu.item_rects.len() + 1);
        let first_entry = menu.item_rects[0];
        let expected_id = narrow_desc.items[first_entry.index].id;
        assert_eq!(
            state.handle_click(&narrow_desc, first_entry.rect.center()),
            Some(expected_id)
        );
        assert!(!state.overflow_open);
    }

    #[test]
    fn toolbar_item_emits_duotone_icon_with_stable_shape_across_24_states() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{DuotonePreset, IconAtlas};

        let desc = ToolbarDesc::new(
            Rect::new(0.0, 0.0, 200.0, 32.0),
            vec![
                ToolbarItem::button(1, "Copy").with_icon(DuotonePreset::Copy),
                ToolbarItem::toggle(2, "Filter").with_icon(DuotonePreset::Filter),
            ],
        );
        let layout = desc.layout();
        let tokens = ToolbarTokens::standard();
        let state = ToolbarState::new();
        let mut atlas = IconAtlas::new();
        let mut counts = Vec::new();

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
                        let mut out = emit_toolbar_item(
                            &desc,
                            &state,
                            0,
                            layout.rects[0].expect("button"),
                            control,
                            &[],
                            tokens,
                        );
                        assert_eq!(out.icons.len(), 1);
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                            &mut out,
                            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                        );
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "ToolbarItem 24-state primitive counts diverged: {counts:?}"
        );
        assert!(counts[0] > 2);
    }

    #[test]
    fn toolbar_background_blocks_ancestor_hover_and_items_elevate_above_bar() {
        use unbound_input::{PointerConfig, Router};

        let mut desc = desc();
        desc.z = 120;
        let state = ToolbarState::new();
        let layout = desc.layout();
        let tokens = ToolbarTokens::standard();

        let bar = emit_toolbar(&desc, tokens);
        let bar_hit = bar.hit.clone().expect("toolbar bar hit barrier");
        assert_eq!(bar_hit.node, 0);
        assert_eq!(bar_hit.layer, CONTROL_LAYER);
        assert_eq!(bar_hit.z, 120);
        assert_eq!(bar_hit.bounds, desc.rect);
        assert_eq!(bar_hit.cursor, Some(CursorKind::Default));
        assert!(bar_hit.block_ancestor_hover);

        let btn_rect = layout.rects[0].expect("button");
        let button = emit_toolbar_item(
            &desc,
            &state,
            0,
            btn_rect,
            ControlState::default(),
            &[],
            tokens,
        );
        let btn_hit = button.hit.clone().expect("button hit");
        assert_eq!(btn_hit.z, 121);

        let toggle_rect = layout.rects[1].expect("toggle");
        let toggle = emit_toolbar_item(
            &desc,
            &state,
            1,
            toggle_rect,
            ControlState::default(),
            &[],
            tokens,
        );
        let toggle_hit = toggle.hit.clone().expect("toggle hit");
        assert_eq!(toggle_hit.z, 121);

        let mut collector = crate::SceneCollector::default();
        let stage_hit =
            HitRegion::new(9000, CONTROL_LAYER, 10, desc.rect).with_ancestor_hover(true);
        collector.push(
            9000,
            WidgetOutput {
                hit: Some(stage_hit),
                ..WidgetOutput::default()
            },
        );
        collector.push(1, button);
        collector.push(2, toggle);
        collector.push(8000, bar);

        let mut router = Router::new(PointerConfig::default());
        router.set_regions(collector.regions);
        let _ = router.pointer_move(btn_rect.center());
        assert_eq!(router.hover(), Some(1));
        assert!(!router.is_hovered(9000));

        let sep_rect = layout.rects[2].expect("separator");
        let _ = router.pointer_move(sep_rect.center());
        assert_eq!(router.hover(), Some(0));
        assert!(!router.is_hovered(9000));

        let _ = router.pointer_down(btn_rect.center(), 0.0);
        assert_eq!(router.hover(), Some(1));
    }

    #[test]
    fn toolbar_item_z_saturates_at_u16_max() {
        let mut desc = desc();
        desc.z = u16::MAX;
        let state = ToolbarState::new();
        let layout = desc.layout();
        let button = emit_toolbar_item(
            &desc,
            &state,
            0,
            layout.rects[0].expect("button"),
            ControlState::default(),
            &[],
            ToolbarTokens::standard(),
        );
        assert_eq!(button.hit.expect("button hit").z, u32::from(u16::MAX));
    }

    #[test]
    fn overflow_menu_wheel_updates_scroll_and_shifts_visible_rows() {
        let items: Vec<ToolbarItem> = (1..=20u64)
            .map(|id| ToolbarItem::button(id, format!("Action {id}")))
            .collect();
        let desc = ToolbarDesc::new(Rect::new(0.0, 0.0, 120.0, 36.0), items)
            .with_viewport(Rect::new(0.0, 0.0, 640.0, 220.0));
        let layout = desc.layout();
        let mut state = ToolbarState::new();
        state.overflow_open = true;

        let before = emit_toolbar_overflow_menu(&desc, &layout, &state, ToolbarTokens::standard());
        let first_before = before.overlays[0]
            .a11y
            .first()
            .expect("overflow menu must emit visible row")
            .1
            .label
            .clone();

        assert!(state.handle_wheel(&desc, OVERFLOW_MENU_ROW_HEIGHT * 3.0));
        assert!(state.overflow_scroll_y >= OVERFLOW_MENU_ROW_HEIGHT * 2.5);

        let after = emit_toolbar_overflow_menu(&desc, &layout, &state, ToolbarTokens::standard());
        let first_after = after.overlays[0]
            .a11y
            .first()
            .expect("scrolled overflow menu must emit visible row")
            .1
            .label
            .clone();
        assert_ne!(
            first_before, first_after,
            "wheel scroll must advance visible rows in toolbar overflow menu"
        );
    }

    #[test]
    fn toolbar_defaults_allow_reorder_true_and_exempts_pinned_right() {
        let d = ToolbarDesc::new(
            Rect::new(0.0, 0.0, 400.0, TOOLBAR_HEIGHT),
            vec![
                ToolbarItem::button(1, "New"),
                ToolbarItem::separator(),
                ToolbarItem::button(2, "Open"),
                ToolbarItem::button(3, "Save"),
                ToolbarItem::button(99, "Settings").pinned_right(),
            ],
        )
        .with_persist_key("toolbar/editor/main");
        assert!(d.allow_reorder);
        let mut state = ToolbarState::new();

        let layout = d.layout();
        let btn1 = layout.rects[0].expect("btn1");
        let btn1_center = Vec2::new(btn1.origin.x + 16.0, btn1.origin.y + 16.0);
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(1),
                position: btn1_center,
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(btn1_center.x + 2.0, btn1_center.y),
                delta: Vec2::new(2.0, 0.0),
            },
        1_060,
        ));
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(btn1_center.x + 2.0, btn1_center.y),
                button: PointerButton::Left,
            },
        1_200,
        ));
        assert_eq!(
            state.drain_events(),
            vec![ToolbarEvent::ItemClicked { id: 1 }]
        );
        assert!(!state.is_persisted_reorder_dirty());

        let pinned_rect = layout.rects[4].expect("pinned");
        let pinned_center = Vec2::new(pinned_rect.origin.x + 16.0, pinned_rect.origin.y + 16.0);
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(99),
                position: pinned_center,
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(!state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(99),
                position: Vec2::new(20.0, pinned_center.y),
                delta: Vec2::new(-300.0, 0.0),
            },
        1_060,
        ));
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Up {
                target: Some(99),
                position: pinned_center,
                button: PointerButton::Left,
            },
        1_200,
        ));
        assert_eq!(
            state.drain_events(),
            vec![ToolbarEvent::ItemClicked { id: 99 }]
        );
        assert!(!state.is_persisted_reorder_dirty());

        state.set_focused_item(Some(4));
        assert!(!state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_UP));
        assert!(!state.is_persisted_reorder_dirty());
    }

    #[test]
    fn toolbar_main_zone_drag_separator_isomorphic_reorder_and_insertion_line() {
        let d = ToolbarDesc::new(
            Rect::new(0.0, 0.0, 400.0, TOOLBAR_HEIGHT),
            vec![
                ToolbarItem::button(1, "New"),
                ToolbarItem::separator(),
                ToolbarItem::button(2, "Open"),
                ToolbarItem::button(3, "Save"),
                ToolbarItem::button(99, "Settings").pinned_right(),
            ],
        )
        .with_persist_key("toolbar/editor/main");
        let mut state = ToolbarState::new();
        let layout = d.layout();

        assert!(
            render_toolbar_reorder_indicator(&d, &state)
                .primitives
                .is_empty()
        );

        let btn1 = layout.rects[0].expect("btn1");
        let btn3 = layout.rects[3].expect("btn3");
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(btn1.origin.x + 10.0, btn1.origin.y + 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(btn3.max().x - 2.0, btn1.origin.y + 16.0),
                delta: Vec2::new(100.0, 0.0),
            },
        1_060,
        ));
        assert!(state.is_reordering());
        assert!(!state.is_persisted_reorder_dirty());

        let indicator = render_toolbar_reorder_indicator(&d, &state);
        assert_eq!(indicator.primitives.len(), 1);
        assert!(
            (indicator.primitives[0].size[0] - REORDER_INSERTION_LINE_THICKNESS_DP).abs() < 0.01
        );
        assert_eq!(
            indicator.primitives[0].fill_token_or_uv as u16,
            Token::PRIMARY.raw()
        );

        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(btn3.max().x - 2.0, btn1.origin.y + 16.0),
                button: PointerButton::Left,
            },
        1_200,
        ));
        assert!(!state.is_reordering());
        assert_eq!(state.projected_main_item_indices(&d), vec![1, 2, 3, 0]);
        assert!(state.take_persisted_reorder_dirty());

        let projected = state.projected_desc(&d);
        assert_eq!(projected.items.last().map(|i| i.id), Some(99));
        assert!(projected.items.last().is_some_and(|i| i.pinned_right));

        state.set_focused_item(Some(1));
        assert!(state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_DOWN));
        assert_eq!(state.projected_main_item_indices(&d), vec![2, 1, 3, 0]);
        assert_eq!(state.focused_item(), Some(1));
        assert!(state.take_persisted_reorder_dirty());
    }

    #[test]
    fn toolbar_esc_cancel_zero_dirty_persist_roundtrip_and_focus_context() {
        let d = ToolbarDesc::new(
            Rect::new(0.0, 0.0, 400.0, TOOLBAR_HEIGHT),
            vec![
                ToolbarItem::button(1, "New"),
                ToolbarItem::button(2, "Open"),
                ToolbarItem::button(3, "Save"),
                ToolbarItem::button(99, "Pin").pinned_right(),
            ],
        )
        .with_persist_key("toolbar/main");
        let mut state = ToolbarState::new();
        state.set_focused_item(Some(2));

        assert!(state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_TOP));
        assert_eq!(state.projected_main_item_indices(&d), vec![2, 0, 1]);
        assert!(state.take_persisted_reorder_dirty());

        let layout = state.projected_desc(&d).layout();
        let first = layout.rects[0].expect("first");
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(3),
                position: Vec2::new(first.origin.x + 10.0, first.origin.y + 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(3),
                position: Vec2::new(first.origin.x + 120.0, first.origin.y + 16.0),
                delta: Vec2::new(110.0, 0.0),
            },
        1_060,
        ));
        assert!(state.is_reordering());
        assert!(state.handle_key_event(&d, &KeyChord::new(KeyName::Named("Escape"))));
        assert!(!state.is_reordering());
        assert!(!state.is_persisted_reorder_dirty());
        assert_eq!(state.projected_main_item_indices(&d), vec![2, 0, 1]);

        let exported = state.export_reorder_layout(&d).expect("exported");
        let mut restored = ToolbarState::new();
        assert!(restored.hydrate_reorder_layout(&exported));
        assert!(!restored.is_persisted_reorder_dirty());
        assert_eq!(restored.persisted_reorder_revision(), 0);
        assert_eq!(restored.projected_main_item_indices(&d), vec![2, 0, 1]);

        let tokens = ToolbarTokens::standard();
        let main_out = emit_toolbar_item(
            &d,
            &state,
            0,
            Rect::new(0.0, 0.0, 32.0, 32.0),
            ControlState::default(),
            &[],
            tokens,
        );
        assert!(main_out.focus_emits.iter().any(|emit| {
            matches!(
                emit,
                crate::FocusEmit::Node(n) if n.shortcut_context == Some(builtin_contexts::REORDERABLE_ITEM)
            )
        }));
        let pinned_out = emit_toolbar_item(
            &d,
            &state,
            3,
            Rect::new(360.0, 0.0, 32.0, 32.0),
            ControlState::default(),
            &[],
            tokens,
        );
        assert!(pinned_out.focus_emits.iter().all(|emit| {
            matches!(
                emit,
                crate::FocusEmit::Node(n) if n.shortcut_context.is_none()
            )
        }));
    }

    #[test]
    fn toolbar_overflow_menu_uses_surface_chrome_menu_elevation_and_8dp_4dp_radii() {
        let items: Vec<ToolbarItem> = (0..8)
            .map(|i| ToolbarItem::button(i as u64 + 1, format!("Tool {i}")))
            .collect();
        let desc = ToolbarDesc::new(Rect::new(20.0, 16.0, 140.0, 40.0), items)
            .with_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0));
        let layout = desc.layout();
        let state = ToolbarState {
            overflow_open: true,
            ..ToolbarState::new()
        };
        let out = emit_toolbar_overflow_menu(&desc, &layout, &state, ToolbarTokens::standard());
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        let chrome = ov
            .surface_chrome
            .expect("Toolbar overflow menu must attach SurfaceChrome::overlay");
        assert_eq!(chrome.role, crate::SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            crate::OverlayElevationTier::Menu.shadow_radius()
        );
        assert_eq!(
            unbound_math::f16::unpack_radii(ov.primitives[0].corner_radii),
            [4.0; 4]
        );

        let acrylic = chrome.resolve(crate::SurfaceContext::default().with_supports_backdrop(true));
        assert!(acrylic.backdrop.is_some());
        assert_eq!(acrylic.primitives.len(), 1);

        let flat = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Flat,
            ..crate::SurfaceContext::default()
        });
        assert!(flat.backdrop.is_none());
        assert_eq!(flat.primitives.len(), 1);
        assert_eq!(flat.primitives[0].shadow_blur, 0);
    }
}
