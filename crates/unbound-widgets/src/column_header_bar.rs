use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{PrimType, SubElement};
use unbound_input::{
    CursorKind, FocusId, FocusNode, HitRegion, KeyChord, KeyName, PointerButton, PointerEvent,
    builtin_commands, commands::builtin_contexts,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use unbound_anim::{IconMotionSlot, IconMotionTier, SemanticIconMotion};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};

use crate::primitive::{glyphs as emit_glyphs, instance, surface};
use crate::reorder::{
    DragFinish, DropPlacement, LinearDropPosition, LinearOrderOverlay, LinearReconciledNode,
    PersistedReorderLayout, REORDER_INSERTION_LINE_THICKNESS_DP, ReorderAxis, ReorderDragSession,
    ReorderDropTarget, ReorderMoveDirection, compute_drop_placement_in_rect,
    derive_disambiguated_keys, reconcile_linear, sanitize_linear_overlay,
};
use crate::scroll::PersistKey;
use crate::table::SortDir;
use crate::{ControlState, WidgetOutput};
use crate::{IconDrawCommand, IconMotionBinding};

const LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

pub const COLUMN_HEADER_BAR_HEIGHT: f32 = 32.0;

pub const COLUMN_RESIZE_HANDLE_WIDTH: f32 = 8.0;

pub const COLUMN_FILTER_BUTTON_WIDTH: f32 = 20.0;

pub const COLUMN_DEFAULT_MIN_WIDTH: f32 = 48.0;

pub const COLUMN_DEFAULT_MAX_WIDTH: f32 = 1200.0;

pub const COLUMN_DIVIDER_WIDTH: f32 = 1.0;

const DEFAULT_COLUMN_HEADER_Z: u16 = 460;

const CELL_HORIZONTAL_PADDING: f32 = 8.0;

const SORT_ARROW_SIZE: f32 = 12.0;

const UNSORTED_SORT_HINT_OPACITY: f32 = 0.48;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColumnHeaderAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnHeaderSpec {
    pub title: String,
    pub width: f32,
    pub min_width: f32,
    pub max_width: f32,
    pub align: ColumnHeaderAlign,
    pub sortable: bool,
    pub resizable: bool,
    pub filterable: bool,
    pub filter_active: bool,
    pub persist_id: Option<String>,
}

impl ColumnHeaderSpec {
    #[must_use]
    pub fn new(title: impl Into<String>, width: f32) -> Self {
        Self {
            title: title.into(),
            width: width.max(1.0),
            min_width: COLUMN_DEFAULT_MIN_WIDTH,
            max_width: COLUMN_DEFAULT_MAX_WIDTH,
            align: ColumnHeaderAlign::Left,
            sortable: true,
            resizable: true,
            filterable: true,
            filter_active: false,
            persist_id: None,
        }
    }

    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        let raw = id.into();
        self.persist_id = (!raw.is_empty()).then_some(raw);
        self
    }

    #[must_use]
    pub fn with_align(mut self, align: ColumnHeaderAlign) -> Self {
        self.align = align;
        self
    }

    #[must_use]
    pub fn right_aligned(mut self) -> Self {
        self.align = ColumnHeaderAlign::Right;
        self
    }

    #[must_use]
    pub fn with_min_width(mut self, min_width: f32) -> Self {
        self.min_width = min_width.max(1.0);
        if self.max_width < self.min_width {
            self.max_width = self.min_width;
        }
        self
    }

    #[must_use]
    pub fn with_max_width(mut self, max_width: f32) -> Self {
        self.max_width = max_width.max(self.min_width);
        self
    }

    #[must_use]
    pub fn with_sortable(mut self, sortable: bool) -> Self {
        self.sortable = sortable;
        self
    }

    #[must_use]
    pub fn with_resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    #[must_use]
    pub fn with_filterable(mut self, filterable: bool) -> Self {
        self.filterable = filterable;
        self
    }

    #[must_use]
    pub fn with_filter_active(mut self, active: bool) -> Self {
        self.filter_active = active;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnHeaderBarDesc {
    pub rect: Rect,
    pub columns: Vec<ColumnHeaderSpec>,
    pub sort: Option<(usize, SortDir)>,
    pub scroll_x: f32,
    pub leading_inset: f32,
    pub font_size: f32,
    pub show_dividers: bool,
    pub allow_column_reorder: bool,
    pub persist_key: Option<PersistKey>,
    pub z: u16,
}

impl ColumnHeaderBarDesc {
    #[must_use]
    pub fn new(rect: Rect, columns: Vec<ColumnHeaderSpec>) -> Self {
        Self {
            rect,
            columns,
            sort: None,
            scroll_x: 0.0,
            leading_inset: 0.0,
            font_size: 12.0,
            show_dividers: true,
            allow_column_reorder: true,
            persist_key: None,
            z: DEFAULT_COLUMN_HEADER_Z,
        }
    }

    #[must_use]
    pub const fn with_allow_column_reorder(mut self, allow: bool) -> Self {
        self.allow_column_reorder = allow;
        self
    }

    #[must_use]
    pub fn with_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.persist_key = Some(key.into());
        self
    }

    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: Option<&ColumnHeaderBarState>,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let keys = self.resolved_column_keys();
        let scroll_x = state.map_or(self.scroll_x, |s| s.scroll_x);
        let scroll_offset = Vec2::new(scroll_x, 0.0);
        let order: Vec<usize> = match state {
            Some(s) => s.projected_column_indices(self),
            None => (0..self.columns.len()).collect(),
        };
        let mut items = Vec::with_capacity(order.len());
        let mut cursor_x = self.rect.origin.x + self.leading_inset - scroll_x;
        for &src_idx in &order {
            let w = self.columns[src_idx].width.max(0.0);
            let screen_rect = Rect::new(cursor_x, self.rect.origin.y, w, self.rect.height());
            cursor_x += w;
            let visible = screen_rect.max().x > self.rect.origin.x
                && screen_rect.origin.x < self.rect.max().x;
            let local_rect = crate::layout_transition::to_container_local_rect(
                screen_rect,
                self.rect.origin,
                scroll_offset,
            );
            let key = crate::layout_transition::stable_layout_item_key(
                "column_header_bar",
                &keys[src_idx],
            );
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Horizontal,
            items,
            suppression: state.map_or(
                crate::layout_transition::ReorderSuppressionSignal::none(),
                ColumnHeaderBarState::layout_transition_suppression,
            ),
        }
    }

    #[must_use]
    pub fn resolved_column_keys(&self) -> Vec<String> {
        derive_disambiguated_keys(
            self.columns
                .iter()
                .map(|col| (col.persist_id.as_deref(), col.title.as_str())),
        )
    }

    #[must_use]
    pub fn with_sort(mut self, sort: Option<(usize, SortDir)>) -> Self {
        self.sort = sort;
        self
    }

    #[must_use]
    pub fn with_scroll_x(mut self, scroll_x: f32) -> Self {
        self.scroll_x = scroll_x.max(0.0);
        self
    }

    #[must_use]
    pub fn with_leading_inset(mut self, leading_inset: f32) -> Self {
        self.leading_inset = leading_inset.max(0.0);
        self
    }

    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size.max(8.0);
        self
    }

    #[must_use]
    pub fn with_dividers(mut self, show_dividers: bool) -> Self {
        self.show_dividers = show_dividers;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn total_width(&self) -> f32 {
        self.leading_inset.max(0.0)
            + self
                .columns
                .iter()
                .map(|col| col.width.max(1.0))
                .sum::<f32>()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColumnHeaderHitKind {
    Column(usize),
    FilterButton(usize),
    ResizeHandle(usize),
}

#[must_use]
pub const fn column_header_sub_node(node: u64, kind: ColumnHeaderHitKind) -> u64 {
    let salt: u64 = match kind {
        ColumnHeaderHitKind::Column(idx) => 0x4348_1000 + idx as u64,
        ColumnHeaderHitKind::FilterButton(idx) => 0x4348_2000 + idx as u64,
        ColumnHeaderHitKind::ResizeHandle(idx) => 0x4348_3000 + idx as u64,
    };
    node ^ salt
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColumnHeaderEvent {
    ColumnClicked {
        column_index: usize,
    },
    ColumnResized {
        column_index: usize,
        width: f32,
    },
    ColumnResizeCommitted {
        column_index: usize,
        width: f32,
    },
    ColumnAutoFitRequested {
        column_index: usize,
    },
    ColumnFilterRequested {
        column_index: usize,
        anchor_rect: [i32; 4],
    },
    ColumnReordered {
        column_index: usize,
        from_visual_index: usize,
        to_visual_index: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnHeaderCellLayout {
    pub index: usize,
    pub cell_rect: Rect,
    pub label_rect: Rect,
    pub sort_arrow_rect: Option<Rect>,
    pub filter_rect: Option<Rect>,
    pub divider_rect: Rect,
    pub resize_rect: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnHeaderBarLayout {
    pub bar_rect: Rect,
    pub content_width: f32,
    pub scroll_x: f32,
    pub cells: Vec<ColumnHeaderCellLayout>,
}

#[must_use]
pub fn compute_column_header_layout(desc: &ColumnHeaderBarDesc) -> ColumnHeaderBarLayout {
    let default_order: Vec<usize> = (0..desc.columns.len()).collect();
    compute_column_header_layout_for_order(desc, &default_order)
}

#[must_use]
pub fn compute_column_header_layout_with_state(
    desc: &ColumnHeaderBarDesc,
    state: &ColumnHeaderBarState,
) -> ColumnHeaderBarLayout {
    let order = state.projected_column_indices(desc);
    compute_column_header_layout_for_order(desc, &order)
}

fn compute_column_header_layout_for_order(
    desc: &ColumnHeaderBarDesc,
    order: &[usize],
) -> ColumnHeaderBarLayout {
    let scroll_x = desc.scroll_x.max(0.0);
    let leading_inset = desc.leading_inset.max(0.0);
    let bar_y = desc.rect.origin.y;
    let bar_h = desc.rect.size.y.max(0.0);
    let mut cursor_x = desc.rect.origin.x + leading_inset - scroll_x;
    let mut cells = Vec::with_capacity(order.len());
    let mut content_width = leading_inset;

    for &idx in order {
        let Some(col) = desc.columns.get(idx) else {
            continue;
        };
        let w = col.width.max(1.0);
        content_width += w;

        let cell_rect = Rect::new(cursor_x, bar_y, w, bar_h);
        let divider_v_inset = (bar_h * 0.28).clamp(5.0, 9.0);
        let divider_rect = Rect::new(
            (cursor_x + w - COLUMN_DIVIDER_WIDTH).round(),
            bar_y + divider_v_inset,
            COLUMN_DIVIDER_WIDTH,
            (bar_h - divider_v_inset * 2.0).max(0.0),
        );

        let resize_rect = col.resizable.then(|| {
            Rect::new(
                cursor_x + w - COLUMN_RESIZE_HANDLE_WIDTH * 0.5,
                bar_y,
                COLUMN_RESIZE_HANDLE_WIDTH,
                bar_h,
            )
        });

        let filter_rect = (col.filterable && w >= COLUMN_FILTER_BUTTON_WIDTH + 16.0).then(|| {
            let fx = cursor_x + w - COLUMN_FILTER_BUTTON_WIDTH - 2.0;
            Rect::new(
                fx,
                bar_y + 2.0,
                COLUMN_FILTER_BUTTON_WIDTH,
                (bar_h - 4.0).max(0.0),
            )
        });

        let mut right_limit = cursor_x + w - CELL_HORIZONTAL_PADDING;
        if let Some(fr) = filter_rect {
            right_limit = fr.origin.x - 2.0;
        }

        let sort_arrow_rect = col.sortable.then(|| {
            let arrow_x = (right_limit - SORT_ARROW_SIZE).max(cursor_x + 4.0);
            let arrow_y = bar_y + (bar_h - SORT_ARROW_SIZE) * 0.5;
            right_limit = arrow_x - 4.0;
            Rect::new(arrow_x, arrow_y, SORT_ARROW_SIZE, SORT_ARROW_SIZE)
        });

        let left_limit = cursor_x + CELL_HORIZONTAL_PADDING;
        let label_rect = Rect::new(
            left_limit,
            bar_y,
            (right_limit - left_limit).max(0.0),
            bar_h,
        );

        cells.push(ColumnHeaderCellLayout {
            index: idx,
            cell_rect,
            label_rect,
            sort_arrow_rect,
            filter_rect,
            divider_rect,
            resize_rect,
        });

        cursor_x += w;
    }

    ColumnHeaderBarLayout {
        bar_rect: desc.rect,
        content_width,
        scroll_x,
        cells,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnResizeDrag {
    pub column_index: usize,
    pub start_x: f32,
    pub initial_width: f32,
    pub current_width: f32,
    pub moved: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnHeaderBarState {
    pub hovered_hit: Option<ColumnHeaderHitKind>,
    pub pressed_hit: Option<ColumnHeaderHitKind>,
    pub active_resize: Option<ColumnResizeDrag>,
    pub scroll_x: f32,
    pub focused_column: Option<usize>,
    reorder_overlay: Option<LinearOrderOverlay>,
    reorder_drag: ReorderDragSession,
    persisted_reorder_dirty: bool,
    persisted_reorder_revision: u64,
    reorder_commit_revision: u64,
    events: Vec<ColumnHeaderEvent>,
}

impl Default for ColumnHeaderBarState {
    fn default() -> Self {
        Self {
            hovered_hit: None,
            pressed_hit: None,
            active_resize: None,
            scroll_x: 0.0,
            focused_column: None,
            reorder_overlay: None,
            reorder_drag: ReorderDragSession::new(ReorderAxis::Horizontal),
            persisted_reorder_dirty: false,
            persisted_reorder_revision: 0,
            reorder_commit_revision: 0,
            events: Vec::new(),
        }
    }
}

impl ColumnHeaderBarState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn is_reordering(&self) -> bool {
        self.reorder_drag.is_dragging()
    }

    #[must_use]
    pub fn reordering_column_key(&self) -> Option<&str> {
        self.reorder_drag.source_id()
    }

    #[must_use]
    pub const fn reorder_drop_target(&self) -> Option<&ReorderDropTarget> {
        self.reorder_drag.drop_target()
    }

    pub fn set_focused_column(&mut self, column_index: Option<usize>) {
        self.focused_column = column_index;
    }

    #[must_use]
    pub const fn focused_column(&self) -> Option<usize> {
        self.focused_column
    }

    #[must_use]
    pub fn projected_column_indices(&self, desc: &ColumnHeaderBarDesc) -> Vec<usize> {
        let Some(overlay) = &self.reorder_overlay else {
            return (0..desc.columns.len()).collect();
        };
        let keys = desc.resolved_column_keys();
        let reconciled = reconcile_linear(&keys, overlay, 0);
        let mut indices = Vec::with_capacity(desc.columns.len());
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
    pub fn export_reorder_layout(
        &self,
        desc: &ColumnHeaderBarDesc,
    ) -> Option<PersistedReorderLayout> {
        let overlay = self.reorder_overlay.as_ref()?;
        let keys = desc.resolved_column_keys();
        let reconciled = reconcile_linear(&keys, overlay, 0);
        Some(PersistedReorderLayout::Linear(reconciled.export_overlay))
    }

    pub fn reset_reorder_layout(&mut self, desc: &ColumnHeaderBarDesc) -> bool {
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
        let mut sig = crate::layout_transition::ReorderSuppressionSignal::from_drag_session(
            &self.reorder_drag,
            rev,
        );
        if self.active_resize.is_some() {
            sig.active_drag = true;
        }
        sig
    }

    pub fn cancel_reorder_drag(&mut self) -> bool {
        let cancelled = self.reorder_drag.cancel();
        if cancelled {
            self.pressed_hit = None;
        }
        cancelled
    }

    fn mark_persisted_reorder_dirty(&mut self) {
        self.persisted_reorder_dirty = true;
        self.persisted_reorder_revision = self.persisted_reorder_revision.saturating_add(1);
    }

    pub fn drain_events(&mut self) -> Vec<ColumnHeaderEvent> {
        std::mem::take(&mut self.events)
    }

    #[must_use]
    pub const fn is_resizing(&self) -> bool {
        self.active_resize.is_some()
    }

    #[must_use]
    pub fn resizing_column(&self) -> Option<usize> {
        self.active_resize.map(|drag| drag.column_index)
    }

    pub fn set_scroll_x(&mut self, scroll_x: f32) {
        self.scroll_x = scroll_x.max(0.0);
    }

    #[must_use]
    pub const fn scroll_x(&self) -> f32 {
        self.scroll_x
    }

    #[must_use]
    pub fn hit_test(&self, desc: &ColumnHeaderBarDesc, point: Vec2) -> Option<ColumnHeaderHitKind> {
        if !desc.rect.contains_point(point) {
            return None;
        }
        let layout = compute_column_header_layout_with_state(desc, self);

        for cell in &layout.cells {
            if let Some(rr) = cell.resize_rect {
                let clipped = rr.intersect(&desc.rect);
                if !clipped.is_empty() && clipped.contains_point(point) {
                    return Some(ColumnHeaderHitKind::ResizeHandle(cell.index));
                }
            }
        }

        for cell in &layout.cells {
            if let Some(fr) = cell.filter_rect {
                let clipped = fr.intersect(&desc.rect);
                if !clipped.is_empty() && clipped.contains_point(point) {
                    return Some(ColumnHeaderHitKind::FilterButton(cell.index));
                }
            }
        }

        for cell in &layout.cells {
            let clipped = cell.cell_rect.intersect(&desc.rect);
            if !clipped.is_empty() && clipped.contains_point(point) {
                return Some(ColumnHeaderHitKind::Column(cell.index));
            }
        }

        None
    }

    #[must_use]
    pub fn cursor_at(&self, desc: &ColumnHeaderBarDesc, point: Vec2) -> CursorKind {
        if self.active_resize.is_some() {
            return CursorKind::ResizeEastWest;
        }
        match self.hit_test(desc, point) {
            Some(ColumnHeaderHitKind::ResizeHandle(_)) => CursorKind::ResizeEastWest,
            Some(ColumnHeaderHitKind::FilterButton(_)) => CursorKind::Pointer,
            Some(ColumnHeaderHitKind::Column(idx)) => {
                if desc.columns.get(idx).is_some_and(|c| c.sortable) {
                    CursorKind::Pointer
                } else {
                    CursorKind::Default
                }
            }
            None => CursorKind::Default,
        }
    }

    pub fn handle_pointer_event(
        &mut self,
        desc: &ColumnHeaderBarDesc,
        event: PointerEvent,
        now_ms: u64,
    ) -> bool {
        match event {
            PointerEvent::Move { position, .. } => {
                if self.active_resize.is_some() {
                    return self.update_resize_drag(desc, position.x);
                }
                if desc.allow_column_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    return self.update_reorder_drag(desc, position, now_ms);
                }
                let next_hover = self.hit_test(desc, position);
                let changed = next_hover != self.hovered_hit;
                self.hovered_hit = next_hover;
                changed
            }
            PointerEvent::Down {
                position,
                button: PointerButton::Left,
                click_count,
                ..
            } => {
                let hit = self.hit_test(desc, position);
                self.hovered_hit = hit;
                self.pressed_hit = hit;
                match hit {
                    Some(ColumnHeaderHitKind::ResizeHandle(idx)) => {
                        self.reorder_drag.cancel();
                        if click_count < 2 {
                            if let Some(col) = desc.columns.get(idx) {
                                self.active_resize = Some(ColumnResizeDrag {
                                    column_index: idx,
                                    start_x: position.x,
                                    initial_width: col.width,
                                    current_width: col.width,
                                    moved: false,
                                });
                            }
                        } else {
                            self.active_resize = None;
                        }
                        true
                    }
                    Some(ColumnHeaderHitKind::FilterButton(_)) => {
                        self.reorder_drag.cancel();
                        true
                    }
                    Some(ColumnHeaderHitKind::Column(idx)) => {
                        self.focused_column = Some(idx);
                        if desc.allow_column_reorder {
                            let keys = desc.resolved_column_keys();
                            if let Some(key) = keys.get(idx) {
                                self.reorder_drag
                                    .begin_press_at(key.clone(), position, now_ms);
                            }
                        }
                        true
                    }
                    None => {
                        self.reorder_drag.cancel();
                        false
                    }
                }
            }
            PointerEvent::DragStart { position, .. } => {
                if self.active_resize.is_none()
                    && let Some(ColumnHeaderHitKind::ResizeHandle(idx)) = self.pressed_hit
                    && let Some(col) = desc.columns.get(idx)
                {
                    self.active_resize = Some(ColumnResizeDrag {
                        column_index: idx,
                        start_x: position.x,
                        initial_width: col.width,
                        current_width: col.width,
                        moved: false,
                    });
                }
                if self.active_resize.is_some() {
                    return true;
                }
                if desc.allow_column_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    return self.update_reorder_drag(desc, position, now_ms);
                }
                false
            }
            PointerEvent::Drag { position, .. } => {
                if self.active_resize.is_some() {
                    return self.update_resize_drag(desc, position.x);
                }
                if desc.allow_column_reorder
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
                self.hovered_hit = self.hit_test(desc, position);
                if let Some(drag) = self.active_resize.take() {
                    self.pressed_hit = None;
                    if drag.moved {
                        self.events.push(ColumnHeaderEvent::ColumnResizeCommitted {
                            column_index: drag.column_index,
                            width: drag.current_width,
                        });
                    }
                    return true;
                }
                if desc.allow_column_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    let pressed = self.pressed_hit.take();
                    match self.reorder_drag.finish_pointer_up_at(now_ms) {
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
                        DragFinish::Click { .. } => {
                            let released = self.hit_test(desc, position);
                            if let Some(ColumnHeaderHitKind::Column(idx)) = pressed
                                && released == Some(ColumnHeaderHitKind::Column(idx))
                                && desc.columns.get(idx).is_some_and(|c| c.sortable)
                            {
                                self.events
                                    .push(ColumnHeaderEvent::ColumnClicked { column_index: idx });
                                return true;
                            }
                            return false;
                        }
                        DragFinish::None => return false,
                    }
                }
                let Some(pressed) = self.pressed_hit.take() else {
                    return false;
                };
                let released = self.hit_test(desc, position);
                if released != Some(pressed) {
                    return false;
                }
                match pressed {
                    ColumnHeaderHitKind::FilterButton(idx) => {
                        let layout = compute_column_header_layout_with_state(desc, self);
                        let anchor = layout
                            .cells
                            .iter()
                            .find(|cell| cell.index == idx)
                            .map(|cell| {
                                let clipped = cell.cell_rect.intersect(&desc.rect);
                                if clipped.is_empty() {
                                    cell.cell_rect
                                } else {
                                    clipped
                                }
                            })
                            .unwrap_or(desc.rect);
                        self.events.push(ColumnHeaderEvent::ColumnFilterRequested {
                            column_index: idx,
                            anchor_rect: rect_to_i32(anchor),
                        });
                        true
                    }
                    ColumnHeaderHitKind::Column(idx) => {
                        if desc.columns.get(idx).is_some_and(|c| c.sortable) {
                            self.events
                                .push(ColumnHeaderEvent::ColumnClicked { column_index: idx });
                            true
                        } else {
                            false
                        }
                    }
                    ColumnHeaderHitKind::ResizeHandle(_) => false,
                }
            }
            PointerEvent::DoubleClick { position, .. } => {
                if let Some(ColumnHeaderHitKind::ResizeHandle(idx)) = self.hit_test(desc, position)
                {
                    self.active_resize = None;
                    self.reorder_drag.cancel();
                    self.pressed_hit = None;
                    self.events
                        .push(ColumnHeaderEvent::ColumnAutoFitRequested { column_index: idx });
                    return true;
                }
                false
            }
            PointerEvent::CaptureLost { .. } => {
                let had_resize = self.active_resize.take().is_some();
                let had_reorder = self.reorder_drag.cancel();
                self.pressed_hit = None;
                had_resize || had_reorder
            }
            _ => false,
        }
    }

    pub fn handle_reorder_command(&mut self, desc: &ColumnHeaderBarDesc, command_id: &str) -> bool {
        if !desc.allow_column_reorder || desc.columns.len() < 2 {
            return false;
        }
        let direction = match command_id {
            builtin_commands::REORDER_MOVE_UP => ReorderMoveDirection::Up,
            builtin_commands::REORDER_MOVE_DOWN => ReorderMoveDirection::Down,
            builtin_commands::REORDER_MOVE_TOP => ReorderMoveDirection::Top,
            builtin_commands::REORDER_MOVE_BOTTOM => ReorderMoveDirection::Bottom,
            _ => return false,
        };
        self.reorder_focused_column(desc, direction)
    }

    pub fn handle_key_event(&mut self, desc: &ColumnHeaderBarDesc, chord: &KeyChord) -> bool {
        if chord.key == KeyName::Named("Escape")
            && !chord.ctrl
            && !chord.alt
            && !chord.meta
            && !chord.shift
        {
            return self.cancel_reorder_drag();
        }
        if !desc.allow_column_reorder || !chord.ctrl || !chord.shift || chord.alt || chord.meta {
            return false;
        }
        let direction = match chord.key {
            KeyName::Named("ArrowLeft" | "ArrowUp") => ReorderMoveDirection::Up,
            KeyName::Named("ArrowRight" | "ArrowDown") => ReorderMoveDirection::Down,
            KeyName::Named("Home") => ReorderMoveDirection::Top,
            KeyName::Named("End") => ReorderMoveDirection::Bottom,
            _ => return false,
        };
        self.reorder_focused_column(desc, direction)
    }

    fn update_reorder_drag(
        &mut self,
        desc: &ColumnHeaderBarDesc,
        position: Vec2,
        now_ms: u64,
    ) -> bool {
        let _ = self.reorder_drag.update_pointer_at(position, now_ms);
        if self.reorder_drag.is_dragging() {
            let target = self.compute_horizontal_drop_target(desc, position);
            self.reorder_drag.set_drop_target(target);
        }
        true
    }

    fn compute_horizontal_drop_target(
        &self,
        desc: &ColumnHeaderBarDesc,
        position: Vec2,
    ) -> Option<ReorderDropTarget> {
        let layout = compute_column_header_layout_with_state(desc, self);
        let keys = desc.resolved_column_keys();
        let first = layout.cells.first()?;
        let last = layout.cells.last()?;

        if position.x < first.cell_rect.origin.x {
            let key = keys.get(first.index)?;
            return Some(ReorderDropTarget::new(key.clone(), DropPlacement::Before));
        }
        if position.x >= last.cell_rect.max().x {
            let key = keys.get(last.index)?;
            return Some(ReorderDropTarget::new(key.clone(), DropPlacement::After));
        }
        for cell in &layout.cells {
            if position.x >= cell.cell_rect.origin.x && position.x < cell.cell_rect.max().x {
                let placement = compute_drop_placement_in_rect(
                    position,
                    cell.cell_rect,
                    ReorderAxis::Horizontal,
                    false,
                );
                let key = keys.get(cell.index)?;
                return Some(ReorderDropTarget::new(key.clone(), placement));
            }
        }
        None
    }

    fn commit_reorder_move(
        &mut self,
        desc: &ColumnHeaderBarDesc,
        source_key: &str,
        target_key: &str,
        position: LinearDropPosition,
    ) -> bool {
        let keys = desc.resolved_column_keys();
        let Some(column_index) = keys.iter().position(|k| k == source_key) else {
            return false;
        };
        let before_order = self.projected_column_indices(desc);
        let Some(from_visual_index) = before_order.iter().position(|&idx| idx == column_index)
        else {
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
        let Some(to_visual_index) = after_order.iter().position(|&idx| idx == column_index) else {
            return false;
        };
        self.reorder_overlay = Some(after_reconciled.export_overlay);
        self.focused_column = Some(column_index);
        self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
        if desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        self.events.push(ColumnHeaderEvent::ColumnReordered {
            column_index,
            from_visual_index,
            to_visual_index,
        });
        true
    }

    fn reorder_focused_column(
        &mut self,
        desc: &ColumnHeaderBarDesc,
        direction: ReorderMoveDirection,
    ) -> bool {
        let Some(column_index) = self.focused_column.filter(|&idx| idx < desc.columns.len()) else {
            return false;
        };
        let keys = desc.resolved_column_keys();
        let Some(source_key) = keys.get(column_index) else {
            return false;
        };
        let before_order = self.projected_column_indices(desc);
        let Some(from_visual_index) = before_order.iter().position(|&idx| idx == column_index)
        else {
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
        let Some(to_visual_index) = after_order.iter().position(|&idx| idx == column_index) else {
            return false;
        };
        self.reorder_overlay = Some(after_reconciled.export_overlay);
        self.focused_column = Some(column_index);
        self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
        if desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        self.events.push(ColumnHeaderEvent::ColumnReordered {
            column_index,
            from_visual_index,
            to_visual_index,
        });
        true
    }

    fn update_resize_drag(&mut self, desc: &ColumnHeaderBarDesc, pointer_x: f32) -> bool {
        let Some(drag) = self.active_resize.as_mut() else {
            return false;
        };
        let Some(col) = desc.columns.get(drag.column_index) else {
            self.active_resize = None;
            return false;
        };
        let delta = pointer_x - drag.start_x;
        let next_width =
            (drag.initial_width + delta).clamp(col.min_width, col.max_width.max(col.min_width));
        if (next_width - drag.current_width).abs() > 0.01 {
            drag.current_width = next_width;
            drag.moved = true;
            self.events.push(ColumnHeaderEvent::ColumnResized {
                column_index: drag.column_index,
                width: next_width,
            });
        }
        true
    }
}

#[must_use]
pub fn emit_column_header_bar_chrome(
    node: u64,
    desc: &ColumnHeaderBarDesc,
    state: &ColumnHeaderBarState,
    control: ControlState,
) -> WidgetOutput {
    let layout = compute_column_header_layout_with_state(desc, state);
    let z = desc.z;
    let mut primitives = Vec::with_capacity(desc.columns.len() * 6 + 2);
    let payloads = Vec::new();
    let mut icons = Vec::new();

    let active_resize_col = state.resizing_column();

    for cell in &layout.cells {
        let col = &desc.columns[cell.index];
        let cell_hovered = matches!(
            state.hovered_hit,
            Some(ColumnHeaderHitKind::Column(i) | ColumnHeaderHitKind::FilterButton(i))
                if i == cell.index
        );
        let cell_pressed = matches!(
            state.pressed_hit,
            Some(ColumnHeaderHitKind::Column(i)) if i == cell.index
        );
        let filter_hovered = matches!(
            state.hovered_hit,
            Some(ColumnHeaderHitKind::FilterButton(i)) if i == cell.index
        );
        let filter_pressed = matches!(
            state.pressed_hit,
            Some(ColumnHeaderHitKind::FilterButton(i)) if i == cell.index
        );
        let resize_hovered = matches!(
            state.hovered_hit,
            Some(ColumnHeaderHitKind::ResizeHandle(i)) if i == cell.index
        );
        let resizing_this = active_resize_col == Some(cell.index);

        let cell_bg = if control.disabled {
            Token::NONE
        } else if cell_pressed {
            Token::PRESSED
        } else if cell_hovered {
            Token::CONTROL_HOVER
        } else {
            Token::NONE
        };
        if cell_bg != Token::NONE {
            primitives.push(surface(cell.cell_rect, 4.0, cell_bg, z));
        }

        if let Some(arrow_rect) = cell.sort_arrow_rect {
            let col_key = column_header_sub_node(node, ColumnHeaderHitKind::Column(cell.index));
            let col_sort_dir = desc
                .sort
                .and_then(|(sort_idx, dir)| (sort_idx == cell.index).then_some(dir));
            let (sort_icon, arrow_color, arrow_opacity, sort_spec, sort_spring, sort_target) =
                match col_sort_dir {
                    Some(dir) => (
                        match dir {
                            SortDir::Ascending => FluentIcon::SortAsc,
                            SortDir::Descending => FluentIcon::SortDesc,
                        },
                        if control.disabled {
                            Token::TEXT_DISABLED
                        } else {
                            Token::TEXT_PRIMARY
                        },
                        1.0,
                        SemanticIconMotion::SortArrows.default_spec(),
                        Some(SemanticIconMotion::SortArrows.spring_profile()),
                        Some(match dir {
                            SortDir::Ascending => 0.0,
                            SortDir::Descending => 1.0,
                        }),
                    ),
                    None => {
                        let hover_visible = !control.disabled && (cell_hovered || cell_pressed);
                        (
                            FluentIcon::Sort,
                            if control.disabled {
                                Token::TEXT_DISABLED
                            } else {
                                Token::TEXT_SECONDARY
                            },
                            if hover_visible {
                                UNSORTED_SORT_HINT_OPACITY
                            } else {
                                0.0
                            },
                            SemanticIconMotion::SemanticRig.default_spec(),
                            None,
                            None,
                        )
                    }
                };
            let sort_slot = if control.disabled {
                IconMotionSlot::new(IconMotionTier::M0)
            } else {
                IconMotionSlot::new(IconMotionTier::M3)
            };
            let mut sort_binding = IconMotionBinding::new(cell.index as u16, sort_slot, sort_spec)
                .with_trigger_node(col_key);
            if let Some(profile) = sort_spring {
                sort_binding = sort_binding.with_spring_profile(profile);
            }
            if let Some(target) = sort_target {
                sort_binding = sort_binding.with_state_target(target);
            }
            icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(sort_icon),
                    arrow_rect,
                    12.0,
                    IconRenderOptions::new(arrow_color)
                        .with_opacity(arrow_opacity)
                        .with_disabled(control.disabled)
                        .with_z(z + 2),
                )
                .with_motion_slot(sort_binding),
            );
        }

        if let Some(fr) = cell.filter_rect {
            let show_filter = col.filter_active
                || cell_hovered
                || cell_pressed
                || filter_hovered
                || filter_pressed;
            if show_filter {
                let btn_bg = if control.disabled {
                    Token::NONE
                } else if filter_pressed {
                    Token::PRESSED
                } else if filter_hovered {
                    Token::CONTROL_HOVER
                } else {
                    Token::NONE
                };
                if btn_bg != Token::NONE {
                    primitives.push(surface(fr, 3.0, btn_bg, z + 1));
                }
                let chev_color = if control.disabled {
                    Token::TEXT_DISABLED
                } else if col.filter_active {
                    Token::PRIMARY
                } else if filter_hovered || filter_pressed {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                };
                let filter_key =
                    column_header_sub_node(node, ColumnHeaderHitKind::FilterButton(cell.index));
                let filter_slot = if control.disabled {
                    IconMotionSlot::new(IconMotionTier::M0)
                } else {
                    IconMotionSlot::new(IconMotionTier::M1)
                };
                let filter_binding = IconMotionBinding::new(
                    0x8000 | (cell.index as u16),
                    filter_slot,
                    SemanticIconMotion::SubtlePress.default_spec(),
                )
                .with_trigger_node(filter_key);
                icons.push(
                    IconDrawCommand::centered(
                        IconSource::fluent(FluentIcon::ChevronDown),
                        fr,
                        12.0,
                        IconRenderOptions::new(chev_color)
                            .with_disabled(control.disabled)
                            .with_z(z + 2),
                    )
                    .with_motion_slot(filter_binding),
                );
            }
        }

        if desc.show_dividers {
            let divider_color = if control.disabled {
                Token::DIVIDER
            } else if resizing_this {
                Token::PRIMARY
            } else if resize_hovered {
                Token::OUTLINE_STRONG
            } else {
                Token::DIVIDER
            };
            let divider_rect = if !control.disabled && (resizing_this || resize_hovered) {
                let bar_h = desc.rect.size.y.max(0.0);
                let active_v_inset = (bar_h * 0.14).clamp(2.0, 4.0);
                Rect::new(
                    cell.divider_rect.origin.x,
                    desc.rect.origin.y + active_v_inset,
                    cell.divider_rect.size.x,
                    (bar_h - active_v_inset * 2.0).max(0.0),
                )
            } else {
                cell.divider_rect
            };
            primitives.push(instance(
                divider_rect,
                [0.0; 4],
                divider_color,
                Token::NONE,
                0.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Border,
                z + 1,
            ));
        }
    }

    if !control.disabled
        && desc.allow_column_reorder
        && state.is_reordering()
        && let Some(drop_target) = state.reorder_drop_target()
    {
        let keys = desc.resolved_column_keys();
        if let Some(target_cell) = layout.cells.iter().find(|c| {
            keys.get(c.index)
                .is_some_and(|k| k == &drop_target.target_id)
        }) {
            let thickness = REORDER_INSERTION_LINE_THICKNESS_DP;
            let raw_x = match drop_target.placement {
                DropPlacement::Before => target_cell.cell_rect.origin.x,
                DropPlacement::After | DropPlacement::IntoGroup => {
                    target_cell.cell_rect.max().x - thickness
                }
            };
            let max_x = (desc.rect.max().x - thickness).max(desc.rect.origin.x);
            let line_x = raw_x.clamp(desc.rect.origin.x, max_x);
            primitives.push(surface(
                Rect::new(line_x, desc.rect.origin.y, thickness, desc.rect.size.y),
                0.0,
                Token::PRIMARY,
                z + 4,
            ));
        }
    }

    if desc.rect.size.x > 0.0 && desc.rect.size.y > 0.0 {
        let bottom_line = Rect::new(
            desc.rect.origin.x,
            (desc.rect.max().y - 1.0).max(desc.rect.origin.y),
            desc.rect.size.x,
            1.0,
        );
        primitives.push(instance(
            bottom_line,
            [0.0; 4],
            Token::DIVIDER,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Border,
            z + 1,
        ));
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: (!control.disabled).then(|| HitRegion::new(node, LAYER, u32::from(z), desc.rect)),
        a11y: Some(
            A11yNode::new(Role::Row, "Column Header Bar", desc.rect).disabled(control.disabled),
        ),
        focusable: false,
        ..Default::default()
    };

    if !control.disabled {
        for cell in &layout.cells {
            let col = &desc.columns[cell.index];

            let clipped_cell = cell.cell_rect.intersect(&desc.rect);
            if !clipped_cell.is_empty() {
                let col_key = column_header_sub_node(node, ColumnHeaderHitKind::Column(cell.index));
                let col_cursor = if col.sortable {
                    CursorKind::Pointer
                } else {
                    CursorKind::Default
                };
                out.with_sub_control(
                    col_key,
                    HitRegion::new(col_key, LAYER, u32::from(z) + 1, clipped_cell)
                        .with_cursor(col_cursor),
                    A11yNode::new(Role::ColumnHeader, col.title.clone(), clipped_cell).clickable(),
                    col.sortable || desc.allow_column_reorder,
                );
                if desc.allow_column_reorder {
                    out.push_focus_node(
                        FocusNode::new(FocusId::new(col_key))
                            .with_shortcut_context(builtin_contexts::REORDERABLE_ITEM),
                    );
                }
            }

            if let Some(fr) = cell.filter_rect {
                let clipped_filter = fr.intersect(&desc.rect);
                if !clipped_filter.is_empty() {
                    let filter_key =
                        column_header_sub_node(node, ColumnHeaderHitKind::FilterButton(cell.index));
                    out.with_sub_control(
                        filter_key,
                        HitRegion::new(filter_key, LAYER, u32::from(z) + 2, clipped_filter)
                            .with_cursor(CursorKind::Pointer),
                        A11yNode::new(
                            Role::Button,
                            format!("Filter {}", col.title),
                            clipped_filter,
                        )
                        .clickable(),
                        false,
                    );
                }
            }

            if let Some(rr) = cell.resize_rect {
                let clipped_resize = rr.intersect(&desc.rect);
                if !clipped_resize.is_empty() {
                    let resize_key =
                        column_header_sub_node(node, ColumnHeaderHitKind::ResizeHandle(cell.index));
                    out.with_sub_control(
                        resize_key,
                        HitRegion::new(resize_key, LAYER, u32::from(z) + 3, clipped_resize)
                            .with_cursor(CursorKind::ResizeEastWest),
                        A11yNode::new(
                            Role::Splitter,
                            format!("Resize {}", col.title),
                            clipped_resize,
                        ),
                        false,
                    );
                }
            }
        }
    }

    out
}

#[must_use]
pub fn emit_column_header_bar_text_layer(
    glyphs: &[GlyphQuad],
    disabled: bool,
    z: u16,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());
    let color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    emit_glyphs(glyphs, color, z + 2, &mut primitives, &mut payloads);
    WidgetOutput {
        primitives,
        payloads,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_column_header_bar(
    node: u64,
    desc: &ColumnHeaderBarDesc,
    state: &ColumnHeaderBarState,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut out = emit_column_header_bar_chrome(node, desc, state, control);
    let text_out = emit_column_header_bar_text_layer(glyphs, control.disabled, desc.z);
    out.append_child_primitives(text_out);
    out
}

fn rect_to_i32(r: Rect) -> [i32; 4] {
    [
        r.origin.x.round() as i32,
        r.origin.y.round() as i32,
        r.size.x.round() as i32,
        r.size.y.round() as i32,
    ]
}

impl crate::skeleton::SkeletonDerivable for ColumnHeaderBarDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let mut remaining_scroll = if self.scroll_x.is_finite() && self.scroll_x > 0.0 {
            self.scroll_x
        } else {
            0.0
        };
        let mut columns = Vec::with_capacity(self.columns.len());
        for (idx, col) in self.columns.iter().enumerate() {
            let raw_w = if col.width.is_finite() && col.width > 0.0 {
                col.width
            } else {
                0.0
            };
            if remaining_scroll >= raw_w {
                remaining_scroll -= raw_w;
                continue;
            }
            let scrolled_into = remaining_scroll;
            let visible_w = raw_w - remaining_scroll;
            remaining_scroll = 0.0;
            let hint = match col.align {
                ColumnHeaderAlign::Right => crate::skeleton::ColumnSkeletonHint::TextRight,
                ColumnHeaderAlign::Left | ColumnHeaderAlign::Center => {
                    if idx == 0 && scrolled_into < 20.0 {
                        crate::skeleton::ColumnSkeletonHint::IconAndLabel
                    } else {
                        crate::skeleton::ColumnSkeletonHint::TextLeft
                    }
                }
            };
            columns.push(crate::skeleton::SkeletonColumnSpec::new(visible_w, hint));
        }
        let header_height = if self.rect.height().is_finite() && self.rect.height() > 0.0 {
            self.rect.height()
        } else {
            COLUMN_HEADER_BAR_HEIGHT
        };
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(32.0);
        let leading_checkbox_width = if self.leading_inset.is_finite() && self.leading_inset > 0.0 {
            self.leading_inset
        } else {
            0.0
        };
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height,
            row_height,
            leading_checkbox_width,
            show_header: viewport.show_header.unwrap_or(false),
            gap: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_desc() -> ColumnHeaderBarDesc {
        ColumnHeaderBarDesc::new(
            Rect::new(0.0, 0.0, 480.0, COLUMN_HEADER_BAR_HEIGHT),
            vec![
                ColumnHeaderSpec::new("Name", 200.0).with_min_width(80.0),
                ColumnHeaderSpec::new("Date Modified", 150.0).with_min_width(90.0),
                ColumnHeaderSpec::new("Size", 100.0)
                    .right_aligned()
                    .with_min_width(60.0),
            ],
        )
        .with_sort(Some((0, SortDir::Ascending)))
    }

    #[test]
    fn layout_applies_scroll_x_dividers_sort_arrow_and_8px_resize_handle() {
        let desc = sample_desc().with_scroll_x(24.0);
        let layout = compute_column_header_layout(&desc);

        assert_eq!(layout.cells.len(), 3);
        assert!((layout.content_width - 450.0).abs() < 0.01);
        assert!((layout.scroll_x - 24.0).abs() < 0.01);

        let c0 = layout.cells[0];
        assert!((c0.cell_rect.origin.x - (-24.0)).abs() < 0.01);
        assert!((c0.cell_rect.size.x - 200.0).abs() < 0.01);
        assert!((c0.divider_rect.size.x - 1.0).abs() < 0.01);
        assert!((c0.divider_rect.origin.x - 175.0).abs() < 0.01);
        assert!((c0.divider_rect.origin.y - 8.96).abs() < 0.01);
        assert!((c0.divider_rect.size.y - 14.08).abs() < 0.01);
        let divider_ratio = c0.divider_rect.size.y / COLUMN_HEADER_BAR_HEIGHT;
        assert!(
            (0.40..=0.44).contains(&divider_ratio),
            "expected rest divider height ratio in 0.40..=0.44, got {divider_ratio}"
        );
        let r0 = c0.resize_rect.expect("column 0 resize handle");
        assert!((r0.size.x - 8.0).abs() < 0.01);
        assert!((r0.origin.x - 172.0).abs() < 0.01);
        assert!(c0.sort_arrow_rect.is_some());
        assert!(c0.filter_rect.is_some());
        assert!(layout.cells[1].sort_arrow_rect.is_some());
        let mut unsortable = sample_desc();
        unsortable.columns[1].sortable = false;
        let unsortable_layout = compute_column_header_layout(&unsortable);
        assert!(unsortable_layout.cells[1].sort_arrow_rect.is_none());
        assert_eq!(desc.columns[2].align, ColumnHeaderAlign::Right);
    }

    #[test]
    fn hit_test_prioritizes_resize_handle_over_filter_and_column() {
        let desc = sample_desc();
        let state = ColumnHeaderBarState::new();

        assert_eq!(
            state.hit_test(&desc, Vec2::new(199.0, 16.0)),
            Some(ColumnHeaderHitKind::ResizeHandle(0))
        );
        assert_eq!(
            state.cursor_at(&desc, Vec2::new(199.0, 16.0)),
            CursorKind::ResizeEastWest
        );

        assert_eq!(
            state.hit_test(&desc, Vec2::new(185.0, 16.0)),
            Some(ColumnHeaderHitKind::FilterButton(0))
        );
        assert_eq!(
            state.cursor_at(&desc, Vec2::new(185.0, 16.0)),
            CursorKind::Pointer
        );

        assert_eq!(
            state.hit_test(&desc, Vec2::new(60.0, 16.0)),
            Some(ColumnHeaderHitKind::Column(0))
        );

        assert_eq!(state.hit_test(&desc, Vec2::new(60.0, 40.0)), None);
    }

    #[test]
    fn pointer_drag_resizes_column_with_clamp_and_commits_on_up() {
        let desc = sample_desc();
        let mut state = ColumnHeaderBarState::new();

        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(200.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(state.is_resizing());
        assert_eq!(state.resizing_column(), Some(0));

        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Drag {
                target: 1,
                position: Vec2::new(240.0, 16.0),
                delta: Vec2::new(40.0, 0.0),
            },
            1_060,
        ));
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Drag {
                target: 1,
                position: Vec2::new(-100.0, 16.0),
                delta: Vec2::new(-340.0, 0.0),
            },
            1_060,
        ));
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(-100.0, 16.0),
                button: PointerButton::Left,
            },
            1_200,
        ));
        assert!(!state.is_resizing());

        let events = state.drain_events();
        assert_eq!(
            events,
            vec![
                ColumnHeaderEvent::ColumnResized {
                    column_index: 0,
                    width: 240.0,
                },
                ColumnHeaderEvent::ColumnResized {
                    column_index: 0,
                    width: 80.0,
                },
                ColumnHeaderEvent::ColumnResizeCommitted {
                    column_index: 0,
                    width: 80.0,
                },
            ]
        );
    }

    #[test]
    fn double_click_on_resize_handle_emits_autofit_request() {
        let desc = sample_desc();
        let mut state = ColumnHeaderBarState::new();

        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::DoubleClick {
                target: 1,
                position: Vec2::new(200.0, 16.0),
            },
            1_000,
        ));
        assert_eq!(
            state.drain_events(),
            vec![ColumnHeaderEvent::ColumnAutoFitRequested { column_index: 0 }]
        );
    }

    #[test]
    fn filter_button_click_emits_filter_requested_and_column_click_emits_sort() {
        let desc = sample_desc();
        let mut state = ColumnHeaderBarState::new();

        let filter_pt = Vec2::new(335.0, 16.0);
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: filter_pt,
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: filter_pt,
                button: PointerButton::Left,
            },
            1_200,
        ));
        let events = state.drain_events();
        assert_eq!(
            events,
            vec![ColumnHeaderEvent::ColumnFilterRequested {
                column_index: 1,
                anchor_rect: [200, 0, 150, 32],
            }]
        );

        let col_pt = Vec2::new(380.0, 16.0);
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: col_pt,
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: col_pt,
                button: PointerButton::Left,
            },
            1_200,
        ));
        assert_eq!(
            state.drain_events(),
            vec![ColumnHeaderEvent::ColumnClicked { column_index: 2 }]
        );
    }

    #[test]
    fn emit_column_header_bar_outputs_dividers_sort_vector_filter_chevron_and_resize_cursor() {
        let desc = sample_desc();
        let mut state = ColumnHeaderBarState::new();
        state.hovered_hit = Some(ColumnHeaderHitKind::Column(1));

        let out = emit_column_header_bar(10, &desc, &state, ControlState::default(), &[]);

        assert_eq!(out.sub_hits.len(), 9);
        assert!(out.sub_hits.iter().any(|h| h.node
            == column_header_sub_node(10, ColumnHeaderHitKind::ResizeHandle(0))
            && h.cursor == Some(CursorKind::ResizeEastWest)));
        assert!(out.sub_hits.iter().any(|h| h.node
            == column_header_sub_node(10, ColumnHeaderHitKind::FilterButton(1))
            && h.cursor == Some(CursorKind::Pointer)));

        assert_eq!(out.icons.len(), 4);
        assert_eq!(out.icons[0].source, IconSource::fluent(FluentIcon::SortAsc));
        assert_eq!(out.icons[1].source, IconSource::fluent(FluentIcon::Sort));
        assert_eq!(
            out.icons[2].source,
            IconSource::fluent(FluentIcon::ChevronDown)
        );
        assert_eq!(out.icons[3].source, IconSource::fluent(FluentIcon::Sort));

        let border_count = out
            .primitives
            .iter()
            .filter(|p| {
                unbound_gpu::data::GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags).2
                    == SubElement::Border as u16
            })
            .count();
        assert_eq!(border_count, 4);
    }

    #[test]
    fn column_header_spec_persist_id_and_deterministic_disambiguation() {
        let desc = ColumnHeaderBarDesc::new(
            Rect::new(0.0, 0.0, 480.0, COLUMN_HEADER_BAR_HEIGHT),
            vec![
                ColumnHeaderSpec::new("Name", 120.0).with_id("col_name"),
                ColumnHeaderSpec::new("Value", 120.0),
                ColumnHeaderSpec::new("Value", 120.0),
                ColumnHeaderSpec::new("Value", 120.0),
            ],
        );
        assert!(desc.allow_column_reorder);
        assert!(desc.persist_key.is_none());
        assert_eq!(
            desc.resolved_column_keys(),
            vec!["col_name", "Value", "Value#2", "Value#3"]
        );
    }

    #[test]
    fn column_header_orthogonal_priority_resize_filter_drag_and_sort() {
        let desc = sample_desc().with_persist_key("table/files/columns");
        let mut state = ColumnHeaderBarState::new();

        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(200.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(state.is_resizing());
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(230.0, 16.0),
                delta: Vec2::new(30.0, 0.0),
            },
            1_060,
        ));
        assert!(state.is_resizing());
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(230.0, 16.0),
                button: PointerButton::Left,
            },
            1_200,
        ));
        assert!(!state.is_persisted_reorder_dirty());
        let _ = state.drain_events();

        let filter_pt = Vec2::new(335.0, 16.0);
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: filter_pt,
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: filter_pt,
                button: PointerButton::Left,
            },
            1_200,
        ));
        assert_eq!(
            state.drain_events(),
            vec![ColumnHeaderEvent::ColumnFilterRequested {
                column_index: 1,
                anchor_rect: [200, 0, 150, 32],
            }]
        );

        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(60.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(62.0, 16.0),
                delta: Vec2::new(2.0, 0.0),
            },
            1_060,
        ));
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(62.0, 16.0),
                button: PointerButton::Left,
            },
            1_200,
        ));
        assert_eq!(
            state.drain_events(),
            vec![ColumnHeaderEvent::ColumnClicked { column_index: 0 }]
        );
        assert!(!state.is_persisted_reorder_dirty());

        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(60.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(430.0, 16.0),
                delta: Vec2::new(370.0, 0.0),
            },
            1_060,
        ));
        assert!(state.is_reordering());
        assert!(!state.is_persisted_reorder_dirty());
        let drag_out = emit_column_header_bar(10, &desc, &state, ControlState::default(), &[]);
        assert!(drag_out.primitives.iter().any(|p| {
            (p.size[0] - REORDER_INSERTION_LINE_THICKNESS_DP).abs() < 0.01
                && (p.fill_token_or_uv as u16) == Token::PRIMARY.raw()
        }));

        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(430.0, 16.0),
                button: PointerButton::Left,
            },
            1_200,
        ));
        assert!(!state.is_reordering());
        assert_eq!(state.projected_column_indices(&desc), vec![1, 2, 0]);
        assert!(state.is_persisted_reorder_dirty());
        assert_eq!(state.persisted_reorder_revision(), 1);
        assert_eq!(
            state.drain_events(),
            vec![ColumnHeaderEvent::ColumnReordered {
                column_index: 0,
                from_visual_index: 0,
                to_visual_index: 2,
            }]
        );
    }

    #[test]
    fn column_header_keyboard_reorder_esc_cancel_and_persist_roundtrip() {
        let desc = sample_desc().with_persist_key("table/files/columns");
        let mut state = ColumnHeaderBarState::new();
        state.set_focused_column(Some(2));

        assert!(state.handle_reorder_command(&desc, builtin_commands::REORDER_MOVE_UP));
        assert_eq!(state.projected_column_indices(&desc), vec![0, 2, 1]);
        assert_eq!(state.focused_column(), Some(2));
        assert!(state.take_persisted_reorder_dirty());
        assert_eq!(state.persisted_reorder_revision(), 1);

        assert!(state.handle_reorder_command(&desc, builtin_commands::REORDER_MOVE_TOP));
        assert_eq!(state.projected_column_indices(&desc), vec![2, 0, 1]);
        assert_eq!(state.focused_column(), Some(2));
        assert!(state.take_persisted_reorder_dirty());

        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(40.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(state.handle_pointer_event(
            &desc,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(380.0, 16.0),
                delta: Vec2::new(340.0, 0.0),
            },
            1_060,
        ));
        assert!(state.is_reordering());
        let esc = KeyChord::new(KeyName::Named("Escape"));
        assert!(state.handle_key_event(&desc, &esc));
        assert!(!state.is_reordering());
        assert!(!state.is_persisted_reorder_dirty());
        assert_eq!(state.projected_column_indices(&desc), vec![2, 0, 1]);

        let exported = state.export_reorder_layout(&desc).expect("exported layout");
        let mut restored = ColumnHeaderBarState::new();
        assert!(restored.hydrate_reorder_layout(&exported));
        assert!(!restored.is_persisted_reorder_dirty());
        assert_eq!(restored.persisted_reorder_revision(), 0);
        assert_eq!(restored.projected_column_indices(&desc), vec![2, 0, 1]);

        let upgraded = ColumnHeaderBarDesc::new(
            Rect::new(0.0, 0.0, 480.0, COLUMN_HEADER_BAR_HEIGHT),
            vec![
                ColumnHeaderSpec::new("Name", 200.0),
                ColumnHeaderSpec::new("Size", 100.0),
                ColumnHeaderSpec::new("Type", 90.0),
            ],
        );
        assert_eq!(restored.projected_column_indices(&upgraded), vec![1, 0, 2]);
        let re_exported = restored
            .export_reorder_layout(&upgraded)
            .expect("re-exported");
        let PersistedReorderLayout::Linear(ov) = re_exported else {
            panic!("expected linear overlay");
        };
        assert!(ov.nodes.iter().any(|n| n.id() == "Date Modified"));
    }

    #[test]
    fn column_header_session_scope_does_not_mark_persisted_dirty() {
        let desc = sample_desc();
        assert!(desc.persist_key.is_none());
        let mut state = ColumnHeaderBarState::new();
        state.set_focused_column(Some(0));
        assert!(state.handle_reorder_command(&desc, builtin_commands::REORDER_MOVE_BOTTOM));
        assert_eq!(state.projected_column_indices(&desc), vec![1, 2, 0]);
        assert!(!state.is_persisted_reorder_dirty());
        assert_eq!(state.persisted_reorder_revision(), 0);
    }

    #[test]
    fn column_header_sort_stable_shape_hover_fade_and_state_morph() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_gpu::data::GpuTransform;
        use unbound_icons::IconAtlas;

        let node = 10u64;
        let unsorted_desc = sample_desc().with_sort(None);
        let asc_desc = sample_desc().with_sort(Some((0, SortDir::Ascending)));
        let desc_desc = sample_desc().with_sort(Some((0, SortDir::Descending)));

        let idle_state = ColumnHeaderBarState::new();
        let mut hover_col1 = ColumnHeaderBarState::new();
        hover_col1.hovered_hit = Some(ColumnHeaderHitKind::Column(1));

        let out_unsorted = emit_column_header_bar(
            node,
            &unsorted_desc,
            &idle_state,
            ControlState::default(),
            &[],
        );
        assert_eq!(out_unsorted.icons.len(), 3);
        for (idx, cmd) in out_unsorted.icons.iter().enumerate() {
            assert_eq!(cmd.source, IconSource::fluent(FluentIcon::Sort));
            assert_eq!(cmd.options.opacity, 0.0);
            let binding = cmd.motion_slot.expect("sort slot binding");
            assert_eq!(
                binding.trigger_node,
                Some(column_header_sub_node(
                    node,
                    ColumnHeaderHitKind::Column(idx)
                ))
            );
            assert_eq!(binding.max_tier(), IconMotionTier::M3);
            assert_eq!(binding.state_target, None);
            assert!(matches!(
                binding.spec,
                unbound_anim::IconMotionSpec::OneShot {
                    category: unbound_anim::MotionCategory::Decorative,
                    trigger: unbound_anim::OneShotTrigger::HoverEnter,
                    duration: unbound_anim::DurationToken::Moderate,
                    easing: unbound_anim::EasingToken::Linear,
                    enter_delay: unbound_anim::EnterDelayToken::Micro,
                    cooldown: unbound_anim::CooldownToken::Standard,
                    ..
                }
            ));
        }

        let out_hover = emit_column_header_bar(
            node,
            &unsorted_desc,
            &hover_col1,
            ControlState::default(),
            &[],
        );
        let sort_icons: Vec<_> = out_hover
            .icons
            .iter()
            .filter(|c| c.source == IconSource::fluent(FluentIcon::Sort))
            .collect();
        assert_eq!(sort_icons.len(), 3);
        assert_eq!(sort_icons[0].options.opacity, 0.0);
        assert!((sort_icons[1].options.opacity - 0.48).abs() < 1e-4);
        assert_eq!(sort_icons[1].options.color, Token::TEXT_SECONDARY);
        assert_eq!(sort_icons[2].options.opacity, 0.0);

        let filter_icon = out_hover
            .icons
            .iter()
            .find(|c| c.source == IconSource::fluent(FluentIcon::ChevronDown))
            .expect("hovered column filter chevron");
        let filter_binding = filter_icon.motion_slot.expect("filter M1 binding");
        assert_eq!(filter_binding.max_tier(), IconMotionTier::M1);

        let out_asc =
            emit_column_header_bar(node, &asc_desc, &idle_state, ControlState::default(), &[]);
        let out_desc =
            emit_column_header_bar(node, &desc_desc, &idle_state, ControlState::default(), &[]);
        assert_eq!(
            out_asc.icons[0].source,
            IconSource::fluent(FluentIcon::SortAsc)
        );
        assert_eq!(
            out_desc.icons[0].source,
            IconSource::fluent(FluentIcon::SortDesc)
        );
        assert_ne!(out_asc.icons[0].source, out_desc.icons[0].source);
        assert_eq!(out_asc.icons[0].options.opacity, 1.0);
        assert_eq!(out_asc.icons[0].options.color, Token::TEXT_PRIMARY);
        assert_eq!(out_desc.icons[0].options.opacity, 1.0);
        assert_eq!(out_desc.icons[0].options.color, Token::TEXT_PRIMARY);
        let asc_binding = out_asc.icons[0].motion_slot.expect("asc binding");
        let desc_binding = out_desc.icons[0].motion_slot.expect("desc binding");
        assert_eq!(asc_binding.state_target, Some(0.0));
        assert_eq!(desc_binding.state_target, Some(1.0));
        assert_eq!(
            asc_binding.spring_profile,
            Some(unbound_anim::IconSpringProfile::SpatialExpressive)
        );
        assert!(matches!(
            asc_binding.spec,
            unbound_anim::IconMotionSpec::StateMorph {
                category: unbound_anim::MotionCategory::Movement,
                trigger: unbound_anim::MorphTrigger::StateChange,
                enter_duration: unbound_anim::DurationToken::Moderate,
                exit_duration: unbound_anim::DurationToken::Gentle,
                ..
            }
        ));

        let out_disabled = emit_column_header_bar(
            node,
            &asc_desc,
            &idle_state,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
        );
        for cmd in &out_disabled.icons {
            assert!(cmd.motion_slot.expect("disabled binding").slot.is_silent());
        }

        let mut atlas = IconAtlas::new();
        let mut resolved_shapes = Vec::new();
        for mut out in [out_unsorted, out_asc, out_desc] {
            IconEmitContext::new(&mut atlas, 1.0)
                .resolve_widget_output(&mut out, &mut vec![GpuTransform::IDENTITY]);
            resolved_shapes.push((out.primitives.len(), out.payloads.len()));
        }
        assert!(
            resolved_shapes.windows(2).all(|w| w[0] == w[1]),
            "sort states must keep constant resolved shape: {resolved_shapes:?}"
        );
    }

    #[test]
    fn divider_elongates_and_strengthens_contrast_on_resize_hover_and_drag() {
        let desc = sample_desc();
        fn vertical_dividers(out: &WidgetOutput) -> Vec<&unbound_gpu::data::GpuPrimitiveInstance> {
            out.primitives
                .iter()
                .filter(|p| {
                    unbound_gpu::data::GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags).2
                        == SubElement::Border as u16
                        && (p.size[0] - COLUMN_DIVIDER_WIDTH).abs() < 0.01
                })
                .collect()
        }

        let idle_state = ColumnHeaderBarState::new();
        let idle_out = emit_column_header_bar(10, &desc, &idle_state, ControlState::default(), &[]);
        let idle_divs = vertical_dividers(&idle_out);
        assert_eq!(idle_divs.len(), 3);
        assert!((idle_divs[0].local_pos[1] - 8.96).abs() < 0.01);
        assert!((idle_divs[0].size[1] - 14.08).abs() < 0.01);
        assert_eq!(idle_divs[0].fill_token_or_uv as u16, Token::DIVIDER.raw());

        let mut hover_state = ColumnHeaderBarState::new();
        hover_state.hovered_hit = Some(ColumnHeaderHitKind::ResizeHandle(0));
        let hover_out =
            emit_column_header_bar(10, &desc, &hover_state, ControlState::default(), &[]);
        let hover_divs = vertical_dividers(&hover_out);
        assert_eq!(hover_divs.len(), 3);
        assert!((hover_divs[0].local_pos[1] - 4.0).abs() < 0.01);
        assert!((hover_divs[0].size[1] - 24.0).abs() < 0.01);
        assert!(hover_divs[0].size[1] > idle_divs[0].size[1]);
        assert_eq!(
            hover_divs[0].fill_token_or_uv as u16,
            Token::OUTLINE_STRONG.raw()
        );
        assert!((hover_divs[1].size[1] - 14.08).abs() < 0.01);
        assert_eq!(hover_divs[1].fill_token_or_uv as u16, Token::DIVIDER.raw());

        let mut drag_state = ColumnHeaderBarState::new();
        assert!(drag_state.handle_pointer_event(
            &desc,
            PointerEvent::Down {
                target: Some(10),
                position: Vec2::new(200.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
            1_000,
        ));
        assert!(drag_state.is_resizing());
        let drag_out = emit_column_header_bar(10, &desc, &drag_state, ControlState::default(), &[]);
        let drag_divs = vertical_dividers(&drag_out);
        assert_eq!(drag_divs.len(), 3);
        assert!((drag_divs[0].local_pos[1] - 4.0).abs() < 0.01);
        assert!((drag_divs[0].size[1] - 24.0).abs() < 0.01);
        assert_eq!(drag_divs[0].fill_token_or_uv as u16, Token::PRIMARY.raw());

        assert_eq!(idle_out.primitives.len(), hover_out.primitives.len());
        assert_eq!(idle_out.primitives.len(), drag_out.primitives.len());
    }

    #[test]
    fn derive_skeleton_trims_leading_columns_by_scroll_x() {
        use crate::skeleton::{SkeletonDerivable, SkeletonPreset, SkeletonViewport};
        let mut desc = sample_desc();
        desc.scroll_x = 120.0;
        let SkeletonPreset::Table { columns, .. } =
            desc.derive_skeleton(SkeletonViewport::new(800.0, 400.0))
        else {
            panic!("expected Table skeleton preset");
        };
        assert_eq!(columns.len(), 3);
        assert!(
            (columns[0].width - 80.0).abs() < 0.01,
            "first column should be trimmed from 200 to 80 when scroll_x=120"
        );
        assert!((columns[1].width - 150.0).abs() < 0.01);

        desc.scroll_x = 250.0;
        let SkeletonPreset::Table { columns: cols2, .. } =
            desc.derive_skeleton(SkeletonViewport::new(800.0, 400.0))
        else {
            panic!("expected Table skeleton preset");
        };
        assert_eq!(cols2.len(), 2);
        assert!(
            (cols2[0].width - 100.0).abs() < 0.01,
            "second column should be trimmed from 150 to 100 when scroll_x=250"
        );
        assert!((cols2[1].width - 100.0).abs() < 0.01);
    }
}
