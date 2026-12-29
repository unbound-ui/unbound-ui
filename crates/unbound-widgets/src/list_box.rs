
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{
    ActivationPolicy, CursorKind, FocusId, FocusNode, HitRegion, KeyChord, KeyDisplayDialect,
    KeyName, PointerButton, PointerEvent, Shape, ShortcutDisplaySpec, builtin_commands,
    commands::builtin_contexts,
};
use unbound_math::{Rect, Vec2};
use unbound_text::search::SearchMatcher;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{TextCtx, WidgetIntent, WidgetReduceOutcome};
use crate::kbd::{KbdSize, KbdVariant};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::reorder::{
    DragFinish, DropPlacement, LinearDropPosition, LinearOrderOverlay, LinearReconciledNode,
    PersistedReorderLayout, REORDER_INSERTION_LINE_THICKNESS_DP, ReorderAutoScrollConfig,
    ReorderAxis, ReorderDragSession, ReorderDropTarget, ReorderMoveDirection,
    compute_drop_placement_in_rect, compute_edge_auto_scroll_delta, derive_disambiguated_keys,
    reconcile_linear, sanitize_linear_overlay,
};
use crate::scroll::PersistKey;
use crate::selection_indicator::{
    SELECTION_INDICATOR_WIDTH, SelectionIndicatorState, push_selection_indicator,
};
use crate::shortcut_hint::{
    emit_shortcut_hint, emit_shortcut_hint_with_shaper,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, FocusEmit, PointerPhase, WidgetOutput};
use crate::ergonomics::{AlignX, AlignY, UiWidget, WidgetInputEvent, WidgetReduceCtx};

pub const LIST_BOX_ROW_HEIGHT: f32 = 32.0;
pub const LIST_BOX_INDICATOR: f32 = SELECTION_INDICATOR_WIDTH;
pub const LIST_BOX_RADIUS: f32 = 4.0;
pub const LIST_BOX_MIN_LABEL_WIDTH: f32 = 64.0;
const LIST_BOX_LABEL_LEFT_INSET: f32 = 16.0;
const LIST_BOX_SHORTCUT_RIGHT_INSET: f32 = 10.0;
const LIST_BOX_SHORTCUT_GAP: f32 = 8.0;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ListBoxItem {
    pub label: String,
    pub shortcut: Option<ShortcutDisplaySpec>,
    pub persist_id: Option<String>,
}

impl ListBoxItem {
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
            persist_id: None,
        }
    }

    #[must_use]
    pub fn with_shortcut(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.shortcut = shortcut;
        self
    }

    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        let raw = id.into();
        self.persist_id = (!raw.is_empty()).then_some(raw);
        self
    }
}

impl From<&str> for ListBoxItem {
    fn from(label: &str) -> Self {
        Self::new(label)
    }
}

impl From<String> for ListBoxItem {
    fn from(label: String) -> Self {
        Self::new(label)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListBoxDesc {
    pub rect: Rect,
    pub items: Vec<String>,
    pub item_ids: Vec<Option<String>>,
    pub item_shortcuts: Vec<Option<ShortcutDisplaySpec>>,
    pub shortcut_dialect: KeyDisplayDialect,
    pub min_label_width: f32,
    pub row_height: f32,
    pub scroll_y: f32,
    pub allow_reorder: bool,
    pub persist_key: Option<PersistKey>,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub disabled: bool,
    pub z: u16,
    pub style_patch: crate::style_patch::StylePatch,
}

impl ListBoxDesc {
    #[must_use]
    pub fn new(rect: Rect, items: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            rect,
            items: items.into_iter().map(Into::into).collect(),
            item_ids: Vec::new(),
            item_shortcuts: Vec::new(),
            shortcut_dialect: KeyDisplayDialect::host_default(),
            min_label_width: LIST_BOX_MIN_LABEL_WIDTH,
            row_height: LIST_BOX_ROW_HEIGHT,
            scroll_y: 0.0,
            allow_reorder: false,
            persist_key: None,
            selected: None,
            hovered: None,
            disabled: false,
            z: 714,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn from_items(rect: Rect, items: impl IntoIterator<Item = ListBoxItem>) -> Self {
        let mut labels = Vec::new();
        let mut ids = Vec::new();
        let mut shortcuts = Vec::new();
        for item in items {
            labels.push(item.label);
            ids.push(item.persist_id);
            shortcuts.push(item.shortcut);
        }
        Self {
            item_ids: ids,
            item_shortcuts: shortcuts,
            ..Self::new(rect, labels)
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
    pub fn with_scroll_y(mut self, scroll_y: f32) -> Self {
        self.scroll_y = if scroll_y.is_finite() {
            scroll_y.max(0.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub fn with_item_ids(mut self, ids: impl IntoIterator<Item = Option<String>>) -> Self {
        self.item_ids = ids.into_iter().collect();
        self
    }

    #[must_use]
    pub fn with_row_id(mut self, index: usize, id: impl Into<String>) -> Self {
        if index >= self.item_ids.len() {
            self.item_ids.resize(index + 1, None);
        }
        let raw = id.into();
        self.item_ids[index] = (!raw.is_empty()).then_some(raw);
        self
    }

    #[must_use]
    pub fn resolved_item_keys(&self) -> Vec<String> {
        derive_disambiguated_keys(self.items.iter().enumerate().map(|(idx, label)| {
            let explicit = self.item_ids.get(idx).and_then(|opt| opt.as_deref());
            (explicit, label.as_str())
        }))
    }

    #[must_use]
    pub fn with_shortcuts(
        mut self,
        shortcuts: impl IntoIterator<Item = Option<ShortcutDisplaySpec>>,
    ) -> Self {
        self.item_shortcuts = shortcuts.into_iter().collect();
        self
    }

    #[must_use]
    pub fn with_row_shortcut(
        mut self,
        index: usize,
        shortcut: Option<ShortcutDisplaySpec>,
    ) -> Self {
        if index >= self.item_shortcuts.len() {
            self.item_shortcuts.resize(index + 1, None);
        }
        self.item_shortcuts[index] = shortcut;
        self
    }

    #[must_use]
    pub const fn with_shortcut_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.shortcut_dialect = dialect;
        self
    }

    #[must_use]
    pub fn with_min_label_width(mut self, width: f32) -> Self {
        self.min_label_width = width.max(0.0);
        self
    }

    #[must_use]
    pub fn shortcut_for_row(&self, index: usize) -> Option<&ShortcutDisplaySpec> {
        self.item_shortcuts.get(index).and_then(Option::as_ref)
    }

    #[must_use]
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }

    #[must_use]
    pub fn hovered(mut self, index: usize) -> Self {
        self.hovered = Some(index);
        self
    }

    #[must_use]
    pub fn with_row_height(mut self, height: f32) -> Self {
        self.row_height = height.max(12.0);
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: Option<&ListBoxState>,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let keys = self.resolved_item_keys();
        let scroll_y = state.map_or(self.scroll_y, |s| s.scroll_y);
        let scroll_offset = Vec2::new(0.0, scroll_y);
        let order: Vec<usize> = match state {
            Some(s) => s.projected_item_indices(self),
            None => (0..self.items.len()).collect(),
        };
        let row_h = if self.row_height > 0.0 {
            self.row_height
        } else {
            LIST_BOX_ROW_HEIGHT
        };
        let mut items = Vec::with_capacity(order.len());
        for (visual_idx, &src_idx) in order.iter().enumerate() {
            let screen_rect = Rect::new(
                self.rect.origin.x,
                self.rect.origin.y + visual_idx as f32 * row_h - scroll_y,
                self.rect.width(),
                row_h,
            );
            let visible = screen_rect.max().y > self.rect.origin.y
                && screen_rect.origin.y < self.rect.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                screen_rect,
                self.rect.origin,
                scroll_offset,
            );
            let key = crate::layout_transition::stable_layout_item_key("list_box", &keys[src_idx]);
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, visible));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: state.map_or(
                crate::layout_transition::ReorderSuppressionSignal::none(),
                ListBoxState::layout_transition_suppression,
            ),
        }
    }

    #[must_use]
    pub fn row_rect(&self, index: usize) -> Option<Rect> {
        if index >= self.items.len() {
            return None;
        }
        let rows = self.items.len().max(1) as f32;
        let height = self.row_height.min(self.rect.height() / rows).max(0.0);
        Some(Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + index as f32 * height,
            self.rect.width(),
            height,
        ))
    }

    #[must_use]
    pub fn row_shortcut_available_width(&self, index: usize) -> f32 {
        let Some(row) = self.row_rect(index) else {
            return 0.0;
        };
        let inner_w =
            (row.width() - LIST_BOX_LABEL_LEFT_INSET - LIST_BOX_SHORTCUT_RIGHT_INSET).max(0.0);
        let reserved_label = self.min_label_width.min(inner_w);
        (inner_w - reserved_label - LIST_BOX_SHORTCUT_GAP).max(0.0)
    }

    #[must_use]
    pub fn shortcut_column_width(&self, text_ctx: Option<&mut TextCtx<'_>>) -> f32 {
        crate::menu::measure_shortcut_column_width(
            self.item_shortcuts
                .iter()
                .filter_map(|s| s.as_ref().filter(|spec| !spec.is_empty())),
            self.shortcut_dialect,
            KbdSize::Xs,
            KbdVariant::Plain,
            text_ctx,
        )
    }

    pub fn row_label_max_width(
        &self,
        index: usize,
        mut text_ctx: Option<&mut TextCtx<'_>>,
    ) -> f32 {
        let Some(row) = self.row_rect(index) else {
            return 0.0;
        };
        let inner_w =
            (row.width() - LIST_BOX_LABEL_LEFT_INSET - LIST_BOX_SHORTCUT_RIGHT_INSET).max(0.0);
        let Some(spec) = self.shortcut_for_row(index).filter(|s| !s.is_empty()) else {
            return inner_w;
        };
        let avail_w = self.row_shortcut_available_width(index);
        let raw_col_w = self.shortcut_column_width(text_ctx.as_deref_mut());
        match crate::menu::resolve_trailing_shortcut_slot(
            spec,
            self.shortcut_dialect,
            KbdSize::Xs,
            avail_w,
            (raw_col_w > 0.0).then_some(raw_col_w),
            0,
            text_ctx,
        ) {
            None => inner_w,
            Some(slot) => (inner_w - slot.slot_width - LIST_BOX_SHORTCUT_GAP).max(0.0),
        }
    }
}

#[must_use]
pub const fn list_box_item_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x700 + index as u64)
}

pub fn reduce_list_box_key(
    desc: &ListBoxDesc,
    selected: &mut Option<usize>,
    chord: &KeyChord,
) -> WidgetReduceOutcome {
    if desc.disabled || desc.items.is_empty() || chord.ctrl || chord.alt || chord.meta {
        return WidgetReduceOutcome::ignored();
    }
    let len = desc.items.len();
    let page = (desc.rect.height() / desc.row_height.max(1.0))
        .floor()
        .max(1.0) as usize;
    match chord.key {
        KeyName::Named("ArrowUp") => {
            let next = match *selected {
                Some(cur) => cur.saturating_sub(1),
                None => len.saturating_sub(1),
            };
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("ArrowDown") => {
            let next = match *selected {
                Some(cur) => (cur + 1).min(len - 1),
                None => 0,
            };
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("Home") => {
            *selected = Some(0);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(0))
        }
        KeyName::Named("End") => {
            let last = len - 1;
            *selected = Some(last);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(last))
        }
        KeyName::Named("PageUp") => {
            let cur = selected.unwrap_or(0);
            let next = cur.saturating_sub(page);
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("PageDown") => {
            let cur = selected.unwrap_or(0);
            let next = (cur + page).min(len - 1);
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("Enter" | "Space") | KeyName::Char(' ') => {
            let active = selected.unwrap_or(0).min(len - 1);
            *selected = Some(active);
            WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                sub_key: Some(active as u64),
            })
        }
        _ => WidgetReduceOutcome::ignored(),
    }
}

pub fn reduce_list_box_command(
    desc: &ListBoxDesc,
    selected: &mut Option<usize>,
    id: &unbound_input::CommandId,
) -> WidgetReduceOutcome {
    if desc.disabled || desc.items.is_empty() {
        return WidgetReduceOutcome::ignored();
    }
    let cmd = id.as_str();
    let action = if cmd == unbound_input::commands::builtin_commands::NAV_UP {
        unbound_input::NavAction::Up
    } else if cmd == unbound_input::commands::builtin_commands::NAV_DOWN {
        unbound_input::NavAction::Down
    } else if cmd == unbound_input::commands::builtin_commands::NAV_HOME {
        unbound_input::NavAction::Home
    } else if cmd == unbound_input::commands::builtin_commands::NAV_END {
        unbound_input::NavAction::End
    } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_UP {
        unbound_input::NavAction::PageUp
    } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_DOWN {
        unbound_input::NavAction::PageDown
    } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
        unbound_input::NavAction::Confirm
    } else {
        return WidgetReduceOutcome::ignored();
    };
    let len = desc.items.len();
    let page_size = (desc.rect.height() / desc.row_height.max(1.0))
        .floor()
        .max(1.0) as usize;
    let initial_focus = if action == unbound_input::NavAction::Confirm {
        Some(selected.unwrap_or(0).min(len - 1))
    } else {
        *selected
    };
    let outcome = unbound_input::step_nav(
        unbound_input::NavTopology::VirtualCollection {
            kind: unbound_input::VirtualCollectionKind::List,
            wrap: false,
        },
        unbound_input::NavState {
            focused_index: initial_focus,
            selected_index: *selected,
            count: len,
            page_size,
        },
        action,
        unbound_input::RovingActivation::FollowFocus,
        None,
    );
    *selected = outcome.selected_index.or(outcome.focused_index);
    if outcome.activated {
        let active = outcome.focused_index.unwrap_or(0);
        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
            sub_key: Some(active as u64),
        })
    } else if let Some(next) = outcome
        .moved
        .then(|| outcome.selected_index.or(outcome.focused_index))
        .flatten()
    {
        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
    } else {
        WidgetReduceOutcome::ignored()
    }
}

#[must_use]
pub fn emit_list_box(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_list_box_with_defaults(node, desc, control, item_glyphs, None)
}

#[must_use]
pub fn emit_list_box_with_defaults(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    emit_list_box_inner(
        node,
        desc,
        control,
        item_glyphs,
        None,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
        style_defaults,
    )
}

#[must_use]
pub fn emit_list_box_with_text_ctx(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    emit_list_box_inner(
        node,
        desc,
        control,
        item_glyphs,
        text_ctx,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
        None,
    )
}

#[must_use]
pub fn emit_list_box_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
    mut shape: F,
) -> WidgetOutput {
    emit_list_box_inner(node, desc, control, item_glyphs, None, Some(&mut shape), None)
}

fn emit_list_box_inner<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
    mut text_ctx: Option<&mut TextCtx<'_>>,
    mut shaper: Option<&mut F>,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::ListBox,
    );
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let hovered = !disabled && control.phase == PointerPhase::Hovered;
    let pressed = !disabled && control.phase == PointerPhase::Pressed;

    let border = if disabled {
        patch.border_disabled.unwrap_or(Token::CONTROL_DISABLED_BORDER)
    } else if control.focused {
        patch.focus_ring.unwrap_or(Token::FOCUS_RING)
    } else if hovered {
        patch.border_hover.unwrap_or(Token::INPUT_BORDER_HOVER)
    } else {
        patch.border.unwrap_or(Token::CONTROL_STROKE)
    };
    let radius = patch.radius.unwrap_or(LIST_BOX_RADIUS);
    let border_width = patch.border_width.unwrap_or(1.0);

    let mut primitives = Vec::with_capacity(3 + desc.items.len() * 2 + item_glyphs.len());
    let mut payloads = Vec::with_capacity(item_glyphs.len());

    primitives.push(outlined(
        rect,
        radius,
        if disabled {
            patch.bg_disabled.unwrap_or(Token::CONTROL_DISABLED_BG)
        } else {
            patch.bg.unwrap_or(Token::CARD_BG)
        },
        border,
        border_width,
        0.0,
        z,
    ));

    let raw_shortcut_col_w = desc.shortcut_column_width(text_ctx.as_deref_mut());

    for index in 0..desc.items.len() {
        let Some(row) = desc.row_rect(index) else {
            continue;
        };
        let selected = desc.selected == Some(index);
        let row_hovered = desc.hovered == Some(index);
        let row_pressed = pressed && !disabled && (row_hovered || desc.hovered.is_none());
        let fill = if disabled {
            patch.bg_disabled.unwrap_or(Token::CONTROL_DISABLED_BG)
        } else if selected {
            patch.bg_checked.unwrap_or(Token::NAV_SELECTED)
        } else if row_pressed {
            patch.bg_pressed.unwrap_or(Token::PRESSED)
        } else if row_hovered || hovered {
            patch.bg_hover.unwrap_or(Token::HOVER)
        } else {
            Token::NONE
        };
        primitives.push(surface(row, 0.0, fill, z + 1));
        push_selection_indicator(
            &mut primitives,
            row,
            SelectionIndicatorState::new(selected, row_pressed, disabled, false),
            z + 2,
        );

        if let Some(spec) = desc.shortcut_for_row(index).filter(|s| !s.is_empty()) {
            let avail_w = desc.row_shortcut_available_width(index);
            if let Some(slot) = crate::menu::resolve_trailing_shortcut_slot(
                spec,
                desc.shortcut_dialect,
                KbdSize::Xs,
                avail_w,
                (raw_shortcut_col_w > 0.0).then_some(raw_shortcut_col_w),
                z + 3,
                text_ctx.as_deref_mut(),
            ) {
                let hint_h = KbdSize::Xs.height();
                let hint_y = row.origin.y + (row.height() - hint_h) * 0.5;
                let hint_x = (row.max().x - LIST_BOX_SHORTCUT_RIGHT_INSET - slot.slot_width)
                    .max(row.origin.x + LIST_BOX_LABEL_LEFT_INSET);
                let mut hint_desc = slot.hint_desc;
                hint_desc.rect = Rect::new(hint_x, hint_y, slot.hint_width, hint_h);
                let hint_state = ControlState {
                    disabled,
                    ..ControlState::default()
                };
                let hint_node = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x750 + index as u64);
                let hint_out = if let Some(shape_fn) = shaper.as_deref_mut() {
                    emit_shortcut_hint_with_shaper(hint_node, &hint_desc, hint_state, shape_fn)
                } else {
                    emit_shortcut_hint(hint_node, &hint_desc, hint_state, text_ctx.as_deref_mut())
                };
                WidgetOutput::extend_primitives_and_payloads(
                    &mut primitives,
                    &mut payloads,
                    hint_out.primitives,
                    hint_out.payloads,
                );
            }
        }
    }

    emit_glyphs(
        item_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z + 3,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, LIST_BOX_RADIUS));

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [LIST_BOX_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Default)
        }),
        a11y: Some({
            let mut list_a11y = A11yNode::new(Role::ListBox, "List box", rect)
                .clickable()
                .disabled(disabled)
                .with_size_of_set(desc.items.len());
            if let Some(sel) = desc.selected.filter(|&index| index < desc.items.len()) {
                list_a11y = list_a11y.with_active_descendant(list_box_item_node(node, sel));
            }
            list_a11y
        }),
        focusable: !disabled,
        focus_emits: (!disabled)
            .then(|| {
                let mut fnode = FocusNode::new(FocusId::new(node))
                    .with_enabled(true)
                    .with_activation(ActivationPolicy::Custom);
                if desc.allow_reorder {
                    fnode = fnode.with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);
                } else {
                    fnode = fnode.with_shortcut_context(unbound_input::commands::builtin_contexts::LIST);
                }
                FocusEmit::Node(fnode)
            })
            .into_iter()
            .collect(),
        focus_visual,
        ..Default::default()
    };

    if !disabled {
        let total = desc.items.len();
        for (index, label) in desc.items.iter().enumerate() {
            if let Some(row) = desc.row_rect(index) {
                let key = list_box_item_node(node, index);
                let item_label = if label.trim().is_empty() {
                    format!("Item {}", index + 1)
                } else {
                    label.clone()
                };
                let mut option = A11yNode::new(Role::ListItem, item_label, row)
                    .clickable()
                    .with_position_in_set(index + 1, total);
                option.selected = desc.selected == Some(index);
                if let Some(spec) = desc.shortcut_for_row(index).filter(|s| !s.is_empty()) {
                    option.description = spec.a11y_label(desc.shortcut_dialect);
                }
                out.with_sub_control(
                    key,
                    HitRegion::new(key, CONTROL_LAYER, u32::from(z) + 1, row)
                        .with_cursor(CursorKind::Default),
                    option,
                    true,
                );
            }
        }
    }

    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListBoxEvent {
    Selected {
        item_index: usize,
    },
    Reordered {
        item_index: usize,
        from_visual_index: usize,
        to_visual_index: usize,
    },
    AutoScrolled {
        scroll_y: f32,
        delta_y: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListBoxState {
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub focused_item: Option<usize>,
    pub scroll_y: f32,
    reorder_overlay: Option<LinearOrderOverlay>,
    reorder_drag: ReorderDragSession,
    persisted_reorder_dirty: bool,
    persisted_reorder_revision: u64,
    reorder_commit_revision: u64,
    events: Vec<ListBoxEvent>,
}

impl Default for ListBoxState {
    fn default() -> Self {
        Self {
            selected: None,
            hovered: None,
            focused_item: None,
            scroll_y: 0.0,
            reorder_overlay: None,
            reorder_drag: ReorderDragSession::new(ReorderAxis::Vertical),
            persisted_reorder_dirty: false,
            persisted_reorder_revision: 0,
            reorder_commit_revision: 0,
            events: Vec::new(),
        }
    }
}

impl ListBoxState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn drain_events(&mut self) -> Vec<ListBoxEvent> {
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
        self.focused_item = item_index;
    }

    #[must_use]
    pub const fn focused_item(&self) -> Option<usize> {
        self.focused_item
    }

    #[must_use]
    pub fn projected_item_indices(&self, desc: &ListBoxDesc) -> Vec<usize> {
        let Some(overlay) = &self.reorder_overlay else {
            return (0..desc.items.len()).collect();
        };
        let keys = desc.resolved_item_keys();
        let reconciled = reconcile_linear(&keys, overlay, 0);
        let mut indices = Vec::with_capacity(desc.items.len());
        for node in reconciled.projected {
            if let LinearReconciledNode::Item(key) = node
                && let Some(idx) = keys.iter().position(|k| k == &key)
            {
                indices.push(idx);
            }
        }
        indices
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
    pub fn export_reorder_layout(&self, desc: &ListBoxDesc) -> Option<PersistedReorderLayout> {
        let overlay = self.reorder_overlay.as_ref()?;
        let keys = desc.resolved_item_keys();
        let reconciled = reconcile_linear(&keys, overlay, 0);
        Some(PersistedReorderLayout::Linear(reconciled.export_overlay))
    }

    pub fn reset_reorder_layout(&mut self, desc: &ListBoxDesc) -> bool {
        self.reorder_drag.cancel();
        let changed = self.reorder_overlay.take().is_some();
        if changed {
            self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
            if desc.persist_key.is_some() {
                self.mark_persisted_reorder_dirty();
            }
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

    #[must_use]
    pub const fn reorder_commit_revision(&self) -> u64 {
        self.reorder_commit_revision
    }

    #[must_use]
    pub const fn layout_transition_suppression(
        &self,
    ) -> crate::layout_transition::ReorderSuppressionSignal {
        let rev = if self.reorder_commit_revision > self.persisted_reorder_revision {
            self.reorder_commit_revision
        } else {
            self.persisted_reorder_revision
        };
        crate::layout_transition::ReorderSuppressionSignal::from_drag_session(
            &self.reorder_drag,
            rev,
        )
    }

    pub fn cancel_reorder_drag(&mut self) -> bool {
        self.reorder_drag.cancel()
    }

    #[must_use]
    pub fn visual_row_rect(&self, desc: &ListBoxDesc, visual_index: usize) -> Option<Rect> {
        let count = desc.items.len();
        if visual_index >= count {
            return None;
        }
        let height = self.effective_row_height(desc);
        Some(Rect::new(
            desc.rect.origin.x,
            desc.rect.origin.y + visual_index as f32 * height - self.scroll_y,
            desc.rect.width(),
            height,
        ))
    }

    #[must_use]
    pub fn hit_test_row(&self, desc: &ListBoxDesc, point: Vec2) -> Option<(usize, usize)> {
        if desc.disabled || !desc.rect.contains_point(point) {
            return None;
        }
        let order = self.projected_item_indices(desc);
        for (visual_idx, &src_idx) in order.iter().enumerate() {
            if let Some(row) = self.visual_row_rect(desc, visual_idx)
                && row.contains_point(point)
            {
                return Some((visual_idx, src_idx));
            }
        }
        None
    }

    pub fn handle_pointer_event(&mut self, desc: &ListBoxDesc, event: PointerEvent, now_ms: u64) -> bool {
        if desc.disabled {
            return false;
        }
        match event {
            PointerEvent::Move { position, .. } => {
                if desc.allow_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    return self.update_reorder_drag(desc, position, now_ms);
                }
                let next_hover = self.hit_test_row(desc, position).map(|(_, src)| src);
                let changed = next_hover != self.hovered;
                self.hovered = next_hover;
                changed
            }
            PointerEvent::Down {
                position,
                button: PointerButton::Left,
                ..
            } => {
                let Some((_, src_idx)) = self.hit_test_row(desc, position) else {
                    self.reorder_drag.cancel();
                    return false;
                };
                self.hovered = Some(src_idx);
                if desc.allow_reorder {
                    let keys = desc.resolved_item_keys();
                    if let Some(key) = keys.get(src_idx) {
                        self.reorder_drag.begin_press_at(key.clone(), position, now_ms);
                    }
                    true
                } else {
                    self.selected = Some(src_idx);
                    self.focused_item = Some(src_idx);
                    self.events.push(ListBoxEvent::Selected { item_index: src_idx });
                    true
                }
            }
            PointerEvent::DragStart { position, .. } | PointerEvent::Drag { position, .. } => {
                if desc.allow_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    return self.update_reorder_drag(desc, position, now_ms);
                }
                false
            }
            PointerEvent::Up {
                position,
                button: PointerButton::Left,
                ..
            } => {
                self.hovered = self.hit_test_row(desc, position).map(|(_, src)| src);
                if !desc.allow_reorder {
                    return false;
                }
                match self.reorder_drag.finish_pointer_up_at(now_ms) {
                    DragFinish::Click { item_id } => {
                        let keys = desc.resolved_item_keys();
                        if let Some(src_idx) = keys.iter().position(|k| k == &item_id) {
                            self.selected = Some(src_idx);
                            self.focused_item = Some(src_idx);
                            self.events.push(ListBoxEvent::Selected { item_index: src_idx });
                            return true;
                        }
                        false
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
                        true
                    }
                    DragFinish::None => false,
                }
            }
            PointerEvent::CaptureLost { .. } => self.reorder_drag.cancel(),
            _ => false,
        }
    }

    pub fn tick_edge_auto_scroll(&mut self, desc: &ListBoxDesc, dt_secs: f32) -> f32 {
        if desc.disabled || !desc.allow_reorder || !self.reorder_drag.is_dragging() {
            return 0.0;
        }
        let pointer = self.reorder_drag.current_pointer();
        let raw_delta = compute_edge_auto_scroll_delta(
            pointer.y,
            desc.rect.origin.y,
            desc.rect.height(),
            dt_secs,
            ReorderAutoScrollConfig::default(),
        );
        if raw_delta.abs() <= f32::EPSILON {
            return 0.0;
        }
        let max_scroll = self.max_scroll_y(desc);
        let prev = self.scroll_y;
        let next = (prev + raw_delta).clamp(0.0, max_scroll);
        let applied = next - prev;
        if applied.abs() > f32::EPSILON {
            self.scroll_y = next;
            let target = self.compute_vertical_drop_target(desc, pointer);
            self.reorder_drag.set_drop_target(target);
            self.events.push(ListBoxEvent::AutoScrolled {
                scroll_y: next,
                delta_y: applied,
            });
        }
        applied
    }

    pub fn handle_reorder_command(&mut self, desc: &ListBoxDesc, command_id: &str) -> bool {
        if desc.disabled || !desc.allow_reorder || desc.items.len() < 2 {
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

    pub fn handle_key_event(&mut self, desc: &ListBoxDesc, chord: &KeyChord) -> bool {
        if desc.disabled {
            return false;
        }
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
            KeyName::Named("ArrowUp") => ReorderMoveDirection::Up,
            KeyName::Named("ArrowDown") => ReorderMoveDirection::Down,
            KeyName::Named("Home") => ReorderMoveDirection::Top,
            KeyName::Named("End") => ReorderMoveDirection::Bottom,
            _ => return false,
        };
        self.reorder_focused_item(desc, direction)
    }

    fn effective_row_height(&self, desc: &ListBoxDesc) -> f32 {
        let count = desc.items.len().max(1) as f32;
        let total = count * desc.row_height;
        if self.scroll_y > 0.0 || desc.scroll_y > 0.0 || total > desc.rect.height() + f32::EPSILON {
            desc.row_height.max(1.0)
        } else {
            desc.row_height.min(desc.rect.height() / count).max(0.0)
        }
    }

    fn max_scroll_y(&self, desc: &ListBoxDesc) -> f32 {
        let total_h = desc.items.len() as f32 * desc.row_height.max(1.0);
        (total_h - desc.rect.height()).max(0.0)
    }

    fn mark_persisted_reorder_dirty(&mut self) {
        self.persisted_reorder_dirty = true;
        self.persisted_reorder_revision = self.persisted_reorder_revision.saturating_add(1);
    }

    fn update_reorder_drag(&mut self, desc: &ListBoxDesc, position: Vec2, now_ms: u64) -> bool {
        let _ = self.reorder_drag.update_pointer_at(position, now_ms);
        if self.reorder_drag.is_dragging() {
            let target = self.compute_vertical_drop_target(desc, position);
            self.reorder_drag.set_drop_target(target);
        }
        true
    }

    fn compute_vertical_drop_target(
        &self,
        desc: &ListBoxDesc,
        position: Vec2,
    ) -> Option<ReorderDropTarget> {
        let order = self.projected_item_indices(desc);
        let keys = desc.resolved_item_keys();
        let first_idx = *order.first()?;
        let last_idx = *order.last()?;
        let first_rect = self.visual_row_rect(desc, 0)?;
        let last_rect = self.visual_row_rect(desc, order.len().saturating_sub(1))?;

        if position.y < first_rect.origin.y {
            return Some(ReorderDropTarget::new(
                keys.get(first_idx)?.clone(),
                DropPlacement::Before,
            ));
        }
        if position.y >= last_rect.max().y {
            return Some(ReorderDropTarget::new(
                keys.get(last_idx)?.clone(),
                DropPlacement::After,
            ));
        }
        for (visual_idx, &src_idx) in order.iter().enumerate() {
            if let Some(row) = self.visual_row_rect(desc, visual_idx)
                && position.y >= row.origin.y
                && position.y < row.max().y
            {
                let placement = compute_drop_placement_in_rect(
                    position,
                    row,
                    ReorderAxis::Vertical,
                    false,
                );
                return Some(ReorderDropTarget::new(
                    keys.get(src_idx)?.clone(),
                    placement,
                ));
            }
        }
        None
    }

    fn commit_reorder_move(
        &mut self,
        desc: &ListBoxDesc,
        source_key: &str,
        target_key: &str,
        position: LinearDropPosition,
    ) -> bool {
        let keys = desc.resolved_item_keys();
        let Some(item_index) = keys.iter().position(|k| k == source_key) else {
            return false;
        };
        let before_order = self.projected_item_indices(desc);
        let Some(from_visual_index) = before_order.iter().position(|&idx| idx == item_index) else {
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
        let after_order: Vec<usize> = after_reconciled
            .projected
            .iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(key) => keys.iter().position(|k| k == key),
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
        self.focused_item = Some(item_index);
        self.selected = Some(item_index);
        self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
        if desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        self.events.push(ListBoxEvent::Reordered {
            item_index,
            from_visual_index,
            to_visual_index,
        });
        true
    }

    fn reorder_focused_item(
        &mut self,
        desc: &ListBoxDesc,
        direction: ReorderMoveDirection,
    ) -> bool {
        let Some(item_index) = self
            .focused_item
            .or(self.selected)
            .filter(|&idx| idx < desc.items.len())
        else {
            return false;
        };
        let keys = desc.resolved_item_keys();
        let Some(source_key) = keys.get(item_index) else {
            return false;
        };
        let before_order = self.projected_item_indices(desc);
        let Some(from_visual_index) = before_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };

        let mut overlay = self
            .reorder_overlay
            .as_ref()
            .map(|ov| reconcile_linear(&keys, ov, 0).export_overlay)
            .unwrap_or_else(|| LinearOrderOverlay::from_item_ids(keys.iter().cloned()));

        if !overlay.reorder_step(source_key, direction) {
            return false;
        }
        let after_reconciled = reconcile_linear(&keys, &overlay, 0);
        let after_order: Vec<usize> = after_reconciled
            .projected
            .iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(key) => keys.iter().position(|k| k == key),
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
        self.focused_item = Some(item_index);
        self.selected = Some(item_index);
        self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
        if desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        self.events.push(ListBoxEvent::Reordered {
            item_index,
            from_visual_index,
            to_visual_index,
        });
        true
    }
}

#[must_use]
pub fn render_list_box_with_state(
    node: u64,
    desc: &ListBoxDesc,
    state: &ListBoxState,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let order = state.projected_item_indices(desc);
    let projected_items: Vec<String> = order
        .iter()
        .filter_map(|&idx| desc.items.get(idx).cloned())
        .collect();
    let projected_ids: Vec<Option<String>> = order
        .iter()
        .map(|&idx| desc.item_ids.get(idx).cloned().flatten())
        .collect();
    let projected_shortcuts: Vec<Option<ShortcutDisplaySpec>> = order
        .iter()
        .map(|&idx| desc.item_shortcuts.get(idx).cloned().flatten())
        .collect();
    let projected_selected = state
        .selected
        .or(desc.selected)
        .and_then(|src| order.iter().position(|&idx| idx == src));
    let projected_hovered = state
        .hovered
        .or(desc.hovered)
        .and_then(|src| order.iter().position(|&idx| idx == src));

    let projected_desc = ListBoxDesc {
        rect: desc.rect,
        items: projected_items,
        item_ids: projected_ids,
        item_shortcuts: projected_shortcuts,
        shortcut_dialect: desc.shortcut_dialect,
        min_label_width: desc.min_label_width,
        row_height: desc.row_height,
        scroll_y: state.scroll_y,
        allow_reorder: desc.allow_reorder,
        persist_key: desc.persist_key.clone(),
        selected: projected_selected,
        hovered: projected_hovered,
        disabled: desc.disabled,
        z: desc.z,
        style_patch: desc.style_patch,
    };

    let mut out = emit_list_box(node, &projected_desc, control, item_glyphs);

    if !control.disabled
        && !desc.disabled
        && desc.allow_reorder
        && state.is_reordering()
        && let Some(drop_target) = state.reorder_drop_target()
    {
        let keys = desc.resolved_item_keys();
        if let Some(visual_idx) = order
            .iter()
            .position(|&src| keys.get(src).is_some_and(|k| k == &drop_target.target_id))
            && let Some(row_rect) = state.visual_row_rect(desc, visual_idx)
        {
            let thickness = REORDER_INSERTION_LINE_THICKNESS_DP;
            let raw_y = match drop_target.placement {
                DropPlacement::Before => row_rect.origin.y,
                DropPlacement::After | DropPlacement::IntoGroup => row_rect.max().y - thickness,
            };
            let max_y = (desc.rect.max().y - thickness).max(desc.rect.origin.y);
            let line_y = raw_y.clamp(desc.rect.origin.y, max_y);
            out.primitives.push(surface(
                Rect::new(desc.rect.origin.x, line_y, desc.rect.width(), thickness),
                0.0,
                Token::PRIMARY,
                desc.z.saturating_add(4),
            ));
        }
    }

    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListBoxMatch {
    pub index: usize,
    pub label: String,
    pub score: u32,
    pub char_ranges: Vec<(usize, usize)>,
}

#[must_use]
pub fn filter_list_box_items(
    desc: &ListBoxDesc,
    query: &str,
    matcher: &SearchMatcher,
) -> Vec<ListBoxMatch> {
    if query.trim().is_empty() {
        return desc
            .items
            .iter()
            .enumerate()
            .map(|(index, label)| ListBoxMatch {
                index,
                label: label.clone(),
                score: 0,
                char_ranges: Vec::new(),
            })
            .collect();
    }
    let mut matched: Vec<ListBoxMatch> = desc
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, label)| {
            matcher.match_text(label, query).map(|outcome| {
                let char_ranges = outcome
                    .field_matches
                    .first()
                    .map(|fm| fm.char_ranges.clone())
                    .unwrap_or_default();
                ListBoxMatch {
                    index,
                    label: label.clone(),
                    score: outcome.score,
                    char_ranges,
                }
            })
        })
        .collect();
    matched.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
    matched
}

impl UiWidget for ListBoxDesc {
    type State = crate::list_box::ListBoxState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::VirtualCollection { kind: unbound_input::VirtualCollectionKind::List };

    const SKELETON_CONTRACT: crate::skeleton::SkeletonContract =
        crate::skeleton::SkeletonContract::Structured;

    fn initial_state(&self) -> Self::State {
        let mut st = crate::list_box::ListBoxState::new();
        st.selected = self.selected;
        st.scroll_y = self.scroll_y;
        st
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let row_h = if self.row_height > 0.0 {
            self.row_height
        } else {
            crate::list_box::LIST_BOX_ROW_HEIGHT
        };
        let natural_h = (self.items.len() as f32 * row_h).max(row_h);
        Vec2::new(
            self.rect.width().max(220.0),
            self.rect.height().max(natural_h),
        )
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
        let consumed = match event {
            WidgetInputEvent::PointerDown {
                pos,
                button,
                click_count,
                ..
            } => state.handle_pointer_event(
                &desc,
                unbound_input::PointerEvent::Down {
                    target: None,
                    position: *pos,
                    button: *button,
                    click_count: *click_count,
                },
                ctx.now_ms,
            ),
            WidgetInputEvent::PointerMove { pos } => state.handle_pointer_event(
                &desc,
                unbound_input::PointerEvent::Move {
                    target: None,
                    position: *pos,
                    delta: Vec2::ZERO,
                },
                ctx.now_ms,
            ),
            WidgetInputEvent::PointerUp { pos, button } => state.handle_pointer_event(
                &desc,
                unbound_input::PointerEvent::Up {
                    target: None,
                    position: *pos,
                    button: *button,
                },
                ctx.now_ms,
            ),
            WidgetInputEvent::KeyDown(chord) => state.handle_key_event(&desc, chord),
            _ => false,
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot(Some(state)))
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
        desc.scroll_y = state.scroll_y;
        let order = state.projected_item_indices(&desc);
        let projected_items: Vec<String> = order
            .iter()
            .filter_map(|&idx| desc.items.get(idx).cloned())
            .collect();
        if !desc.item_ids.is_empty() {
            desc.item_ids = order
                .iter()
                .map(|&idx| desc.item_ids.get(idx).cloned().flatten())
                .collect();
        }
        if !desc.item_shortcuts.is_empty() {
            desc.item_shortcuts = order
                .iter()
                .map(|&idx| desc.item_shortcuts.get(idx).cloned().flatten())
                .collect();
        }
        desc.selected = state
            .selected
            .and_then(|src_idx| order.iter().position(|&idx| idx == src_idx));
        desc.items = projected_items;
        let row_h = if desc.row_height > 0.0 {
            desc.row_height
        } else {
            crate::list_box::LIST_BOX_ROW_HEIGHT
        };
        let mut glyphs = Vec::new();
        for (i, item) in desc.items.iter().enumerate() {
            let row_rect = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + i as f32 * row_h - desc.scroll_y,
                (rect.width() - 24.0).max(0.0),
                row_h,
            );
            glyphs.extend(text_ctx.shape_line(
                item.as_str(),
                row_rect,
                14.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        crate::list_box::emit_list_box_with_text_ctx(
            node,
            &desc,
            control,
            &mut glyphs,
            Some(text_ctx),
        )
    }
}

impl crate::skeleton::SkeletonDerivable for ListBoxDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(self.row_height);
        crate::skeleton::SkeletonPreset::List {
            rows: viewport.estimated_rows.unwrap_or(0),
            row_height,
            gap: 0.0,
            show_leading: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> ListBoxDesc {
        ListBoxDesc::new(
            Rect::new(0.0, 0.0, 200.0, 128.0),
            ["Alpha", "Beta", "Gamma", "Delta"],
        )
        .selected(1)
    }

    #[test]
    fn rows_stack_without_gaps() {
        let d = desc();
        let first = d.row_rect(0).expect("row 0");
        let second = d.row_rect(1).expect("row 1");
        assert!((first.max().y - second.origin.y).abs() < 1e-4);
        assert_eq!(first.height(), 32.0);
        assert!(d.row_rect(4).is_none());
    }

    #[test]
    fn the_selected_row_draws_a_primary_indicator() {
        let d = desc();
        let output = emit_list_box(1, &d, ControlState::default(), &mut []);
        assert_eq!(output.primitives[3].fill_token_or_uv as u16, Token::NAV_SELECTED.raw());
        let indicator = output.primitives[4];
        assert_eq!(indicator.prim_type(), unbound_gpu::data::PrimType::RoundedRect);
        assert_eq!(indicator.fill_token_or_uv as u16, Token::PRIMARY.raw());
        assert!((indicator.size[0] - 3.0).abs() < 0.01);
        assert!((indicator.size[1] - 16.0).abs() < 0.01);
        assert!((indicator.local_pos[0] - 2.0).abs() < 0.01);
        assert!((indicator.local_pos[1] - 40.0).abs() < 0.01);
        assert!((indicator.opacity() - 1.0).abs() < 0.01);
        assert_eq!(output.primitives[2].opacity(), 0.0);

        let disabled_out = emit_list_box(
            1,
            &d,
            ControlState {
                disabled: true,
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut [],
        );
        assert!((disabled_out.primitives[4].opacity() - 0.30).abs() < 0.02);
        assert!((disabled_out.primitives[4].size[1] - 16.0).abs() < 0.01);
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc().hovered(2);
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_list_box(1, &d, state, &mut []).primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn filter_list_box_items_matches_and_preserves_indices() {
        let d = desc();
        let matcher = SearchMatcher::new();
        let hits = filter_list_box_items(&d, "gam", &matcher);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].index, 2);
        assert_eq!(hits[0].label, "Gamma");
        assert!(!hits[0].char_ranges.is_empty());
    }

    #[test]
    fn row_shortcut_hint_uses_plain_xs_and_hides_in_narrow_rows() {
        let spec = unbound_input::parse_shortcut_str("Ctrl+Shift+P").expect("valid shortcut");
        let wide = ListBoxDesc::from_items(
            Rect::new(0.0, 0.0, 260.0, 64.0),
            [
                ListBoxItem::new("Command Palette").with_shortcut(Some(spec.clone())),
                ListBoxItem::new("Plain Item"),
            ],
        );
        let wide_out = emit_list_box(1, &wide, ControlState::default(), &mut []);
        assert_eq!(wide_out.primitives.len(), 9);
        assert!(
            wide_out
                .primitives
                .iter()
                .filter(|p| p.prim_type() == unbound_gpu::data::PrimType::RoundedRect)
                .count()
                == 5,
            "Plain list_box shortcut hint must emit zero keycap RoundedRect primitives"
        );

        let narrow = ListBoxDesc::from_items(
            Rect::new(0.0, 0.0, 96.0, 64.0),
            [
                ListBoxItem::new("Command Palette").with_shortcut(Some(spec)),
                ListBoxItem::new("Plain Item"),
            ],
        );
        let narrow_out = emit_list_box(1, &narrow, ControlState::default(), &mut []);
        assert_eq!(narrow_out.primitives.len(), 5);
    }

    #[test]
    fn list_box_emits_size_of_set_pos_in_set_and_active_descendant() {
        let mut desc = ListBoxDesc::new(
            Rect::new(0.0, 0.0, 200.0, 140.0),
            vec!["One".to_owned(), "Two".to_owned(), "Three".to_owned()],
        );
        desc.selected = Some(1);
        let out = emit_list_box(99, &desc, ControlState::default(), &mut []);
        let list = out.a11y.expect("list box a11y");
        assert_eq!(list.role, Role::ListBox);
        assert_eq!(list.size_of_set, Some(3));
        assert!(list.active_descendant.is_some());
        assert_eq!(out.sub_a11y.len(), 3);
        assert_eq!(out.sub_a11y[1].1.pos_in_set, Some(2));
        assert_eq!(out.sub_a11y[1].1.size_of_set, Some(3));
        assert_eq!(list.active_descendant, Some(out.sub_a11y[1].0));
    }

    #[test]
    fn list_box_defaults_allow_reorder_false_and_disambiguates_item_keys() {
        let d = ListBoxDesc::from_items(
            Rect::new(0.0, 0.0, 200.0, 128.0),
            [
                ListBoxItem::new("Mirror").with_id("rule_primary"),
                ListBoxItem::new("Backup"),
                ListBoxItem::new("Backup"),
            ],
        );
        assert!(!d.allow_reorder);
        assert!(d.persist_key.is_none());
        assert_eq!(
            d.resolved_item_keys(),
            vec!["rule_primary", "Backup", "Backup#2"]
        );

        let mut state = ListBoxState::new();
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(40.0, 96.0),
                delta: Vec2::new(0.0, 80.0),
            },
        1_060,
        ));
        assert!(!state.is_reordering());
        assert_eq!(state.selected, Some(0));
        assert!(!state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_DOWN));
    }

    #[test]
    fn list_box_opt_in_drag_reorder_insertion_line_and_edge_auto_scroll() {
        let d = ListBoxDesc::new(
            Rect::new(0.0, 0.0, 200.0, 96.0),
            ["R0", "R1", "R2", "R3", "R4", "R5"],
        )
        .with_allow_reorder(true)
        .with_persist_key("settings/mirror_rules/order");
        let mut state = ListBoxState::new();

        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(40.0, 18.0),
                delta: Vec2::new(0.0, 2.0),
            },
        1_060,
        ));
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(40.0, 18.0),
                button: PointerButton::Left,
            },
        1_200,
        ));
        assert_eq!(state.drain_events(), vec![ListBoxEvent::Selected { item_index: 0 }]);
        assert!(!state.is_persisted_reorder_dirty());

        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(40.0, 90.0),
                delta: Vec2::new(0.0, 74.0),
            },
        1_060,
        ));
        assert!(state.is_reordering());
        assert!(!state.is_persisted_reorder_dirty());

        let scrolled = state.tick_edge_auto_scroll(&d, 0.1);
        assert!(scrolled > 0.0);
        assert!(state.scroll_y > 0.0);

        let drag_out = render_list_box_with_state(1, &d, &state, ControlState::default(), &mut []);
        assert!(drag_out.primitives.iter().any(|p| {
            (p.size[1] - REORDER_INSERTION_LINE_THICKNESS_DP).abs() < 0.01
                && (p.fill_token_or_uv as u16) == Token::PRIMARY.raw()
        }));

        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(40.0, 90.0),
                button: PointerButton::Left,
            },
        1_200,
        ));
        assert!(!state.is_reordering());
        assert!(state.take_persisted_reorder_dirty());
        assert_eq!(state.persisted_reorder_revision(), 1);
        assert_ne!(state.projected_item_indices(&d)[0], 0);
    }

    #[test]
    fn list_box_keyboard_reorder_esc_rollback_and_persist_roundtrip() {
        let d = ListBoxDesc::new(
            Rect::new(0.0, 0.0, 200.0, 128.0),
            ["Alpha", "Beta", "Gamma", "Delta"],
        )
        .with_allow_reorder(true)
        .with_persist_key("list/custom");
        let mut state = ListBoxState::new();
        state.set_focused_item(Some(1));

        assert!(state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_UP));
        assert_eq!(state.projected_item_indices(&d), vec![1, 0, 2, 3]);
        assert_eq!(state.focused_item(), Some(1));
        assert!(state.take_persisted_reorder_dirty());

        assert!(state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_BOTTOM));
        assert_eq!(state.projected_item_indices(&d), vec![0, 2, 3, 1]);
        assert_eq!(state.focused_item(), Some(1));
        assert!(state.take_persisted_reorder_dirty());

        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(40.0, 110.0),
                delta: Vec2::new(0.0, 94.0),
            },
        1_060,
        ));
        assert!(state.is_reordering());
        let esc = KeyChord::new(KeyName::Named("Escape"));
        assert!(state.handle_key_event(&d, &esc));
        assert!(!state.is_reordering());
        assert!(!state.is_persisted_reorder_dirty());
        assert_eq!(state.projected_item_indices(&d), vec![0, 2, 3, 1]);

        let exported = state.export_reorder_layout(&d).expect("exported");
        let mut restored = ListBoxState::new();
        assert!(restored.hydrate_reorder_layout(&exported));
        assert!(!restored.is_persisted_reorder_dirty());
        assert_eq!(restored.persisted_reorder_revision(), 0);
        assert_eq!(restored.projected_item_indices(&d), vec![0, 2, 3, 1]);

        let out = emit_list_box(1, &d, ControlState::default(), &mut []);
        assert!(out.focus_emits.iter().any(|emit| {
            matches!(
                emit,
                FocusEmit::Node(node) if node.shortcut_context == Some(builtin_contexts::REORDERABLE_ITEM)
            )
        }));
    }

    #[test]
    fn list_box_row_hover_and_pressed_use_calibrated_subtle_tokens() {
        let desc = ListBoxDesc::new(
            Rect::new(0.0, 0.0, 220.0, 120.0),
            ["Alpha", "Beta"],
        )
        .hovered(0);
        let hovered = emit_list_box(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        let pressed = emit_list_box(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_eq!(hovered.primitives.len(), pressed.primitives.len());
        assert_eq!(
            hovered.primitives[1].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert_eq!(
            pressed.primitives[1].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );
    }
}
