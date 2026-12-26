
use std::ops::Range;

use accesskit::Role;
use rustc_hash::FxHashSet;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, instance, outlined, surface};
use crate::scroll::{
    ScrollBarDesc, ScrollPointerEvent, ScrollState, ScrollViewDesc, emit_scrollbar,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlignX {
    #[default]
    Start,
    Center,
    End,
}

impl AlignX {
    #[must_use]
    pub fn offset(self, span: f32, width: f32) -> f32 {
        match self {
            Self::Start => 0.0,
            Self::Center => ((span - width) * 0.5).max(0.0),
            Self::End => (span - width).max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDir {
    Ascending,
    Descending,
}

impl SortDir {
    #[must_use]
    pub fn flip(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnSpec {
    pub title: String,
    pub width: f32,
    pub min_width: f32,
    pub resizable: bool,
    pub sortable: bool,
    pub frozen: bool,
    pub align: AlignX,
}

impl ColumnSpec {
    #[must_use]
    pub fn new(title: impl Into<String>, width: f32) -> Self {
        Self {
            title: title.into(),
            width: width.max(1.0),
            min_width: 48.0,
            resizable: true,
            sortable: true,
            frozen: false,
            align: AlignX::Start,
        }
    }

    #[must_use]
    pub fn right_aligned(mut self) -> Self {
        self.align = AlignX::End;
        self
    }

    #[must_use]
    pub fn frozen(mut self) -> Self {
        self.frozen = true;
        self
    }

    #[must_use]
    pub fn min_width(mut self, min_width: f32) -> Self {
        self.min_width = min_width.max(1.0);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableDesc {
    pub rect: Rect,
    pub label: String,
    pub columns: Vec<ColumnSpec>,
    pub header_height: f32,
    pub row_height: f32,
    pub striped: bool,
    pub gutter_width: f32,
    pub show_border: bool,
    pub row_keys: Vec<u64>,
    pub z: u16,
}

impl TableDesc {
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        state: &TableState,
        row_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let body = self.body_rect();
        let scroll_y = state.offset();
        let scroll_offset = unbound_math::Vec2::new(0.0, scroll_y);
        let row_count = state.row_count().max(row_keys.len());
        let window = state.window(self, row_count);
        let mut items = Vec::with_capacity(window.len());
        for row_idx in window.iter() {
            let screen_rect = self.row_rect(row_idx, scroll_y);
            let visible =
                screen_rect.max().y > body.origin.y && screen_rect.origin.y < body.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                screen_rect,
                body.origin,
                scroll_offset,
            );
            let Some(&key) = row_keys.get(row_idx) else {
                continue;
            };
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: body,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &TableState,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(state, &self.row_keys)
    }

    #[must_use]
    pub fn new(rect: Rect, columns: Vec<ColumnSpec>) -> Self {
        Self {
            rect,
            label: String::new(),
            columns,
            header_height: 32.0,
            row_height: 32.0,
            striped: true,
            gutter_width: 0.0,
            show_border: false,
            row_keys: Vec::new(),
            z: 640,
        }
    }

    #[must_use]
    pub fn with_row_keys(mut self, row_keys: Vec<u64>) -> Self {
        self.row_keys = row_keys;
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn total_width(&self) -> f32 {
        self.columns.iter().map(|column| column.width).sum()
    }

    #[must_use]
    pub fn header_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.size.x,
            self.header_height,
        )
    }

    #[must_use]
    pub fn body_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + self.header_height,
            self.rect.size.x,
            (self.rect.size.y - self.header_height).max(0.0),
        )
    }

    #[must_use]
    pub fn body_height(&self) -> f32 {
        self.body_rect().size.y
    }

    #[must_use]
    pub fn visible_row_count(&self) -> usize {
        let rows = self.body_height() / self.row_height.max(1.0);
        rows.floor().max(0.0) as usize
    }

    #[must_use]
    pub fn column_x(&self, index: usize) -> f32 {
        self.gutter_width
            + self
                .columns
                .iter()
                .take(index)
                .map(|column| column.width)
                .sum::<f32>()
    }

    #[must_use]
    pub fn column_rect(&self, index: usize) -> Option<Rect> {
        let column = self.columns.get(index)?;
        Some(Rect::new(
            self.rect.origin.x + self.column_x(index),
            self.rect.origin.y,
            column.width,
            self.header_height,
        ))
    }

    #[must_use]
    pub fn resize_handle(&self, index: usize) -> Option<Rect> {
        let column = self.columns.get(index)?;
        if !column.resizable {
            return None;
        }
        Some(Rect::new(
            self.rect.origin.x + self.column_x(index) + column.width - 3.0,
            self.rect.origin.y,
            6.0,
            self.rect.size.y,
        ))
    }

    #[must_use]
    pub fn frozen_edge(&self) -> Option<f32> {
        self.columns
            .iter()
            .position(|column| !column.frozen)
            .map(|first_scrolling| self.column_x(first_scrolling))
            .filter(|_| self.columns.first().is_some_and(|column| column.frozen))
    }

    #[must_use]
    pub fn row_rect(&self, row: usize, scroll: f32) -> Rect {
        let body = self.body_rect();
        Rect::new(
            body.origin.x,
            body.origin.y + row as f32 * self.row_height - scroll,
            body.size.x,
            self.row_height,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowWindow {
    pub first: usize,
    pub last: usize,
}

impl RowWindow {
    #[must_use]
    pub fn len(&self) -> usize {
        self.last.saturating_sub(self.first)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> Range<usize> {
        self.first..self.last
    }
}

#[derive(Clone, Debug, Default)]
pub struct TableState {
    scroll: ScrollState,
    sort: Option<(usize, SortDir)>,
    selected: FxHashSet<usize>,
    widths: Vec<f32>,
    resizing: Option<(usize, f32, f32)>,
    total_rows: usize,
    scrollbar_hovered: bool,
    scrollbar_drag: Option<(f32, f32)>,
}

impl TableState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn scroll(&self) -> &ScrollState {
        &self.scroll
    }

    #[must_use]
    pub fn offset(&self) -> f32 {
        self.scroll.offset().y
    }

    pub fn set_row_count(&mut self, row_count: usize) {
        self.total_rows = row_count;
    }

    #[must_use]
    pub fn row_count(&self) -> usize {
        self.total_rows
    }

    pub fn set_scrollbar_hovered(&mut self, hovered: bool) {
        self.scrollbar_hovered = hovered;
    }

    #[must_use]
    pub fn is_dragging_scrollbar(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    #[must_use]
    pub fn scrollbar_desc(&self, desc: &TableDesc, row_count: usize) -> ScrollBarDesc {
        let content = row_count as f32 * desc.row_height;
        let mut bar = ScrollBarDesc::vertical(desc.body_rect(), content, self.offset());
        bar.z = desc.z.saturating_add(6);
        bar.layer = CONTROL_LAYER;
        bar.hovered = self.scrollbar_hovered;
        bar.dragging = self.scrollbar_drag.is_some();
        bar
    }

    pub fn reduce_scrollbar_pointer(
        &mut self,
        desc: &TableDesc,
        row_count: usize,
        event: ScrollPointerEvent,
    ) -> bool {
        self.total_rows = row_count;
        let content = row_count as f32 * desc.row_height;
        let view = ScrollViewDesc::new(desc.body_rect(), Vec2::new(0.0, content));
        match event {
            ScrollPointerEvent::Press(pos) => {
                let bar = self.scrollbar_desc(desc, row_count);
                if !bar.is_overflowing() {
                    return false;
                }
                if bar.thumb_rect().contains_point(pos) {
                    self.scrollbar_drag = Some((pos.y, self.offset()));
                    self.scroll.reveal_scrollbar();
                    return true;
                }
                if let Some(next_y) = bar.jump_offset_for_track_click(pos) {
                    self.scroll.jump_to(&view, Vec2::new(0.0, next_y));
                    return true;
                }
                false
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some((start_pointer, start_offset)) = self.scrollbar_drag else {
                    return false;
                };
                let bar = self.scrollbar_desc(desc, row_count);
                if !bar.is_overflowing() {
                    return false;
                }
                let next_y = bar.offset_for_drag(start_offset, start_pointer, pos.y);
                self.scroll.jump_to(&view, Vec2::new(0.0, next_y));
                true
            }
            ScrollPointerEvent::Release => self.scrollbar_drag.take().is_some(),
        }
    }

    pub fn scroll_by(&mut self, desc: &TableDesc, row_count: usize, delta: f32) -> bool {
        self.total_rows = row_count;
        let content = row_count as f32 * desc.row_height;
        let view = ScrollViewDesc::new(desc.body_rect(), Vec2::new(0.0, content));
        let before = self.scroll.target();
        self.scroll.scroll_by(&view, Vec2::new(0.0, delta));
        self.scroll.target() != before
    }

    pub fn step(
        &mut self,
        desc: &TableDesc,
        row_count: usize,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> bool {
        self.total_rows = row_count;
        let content = row_count as f32 * desc.row_height;
        let view = ScrollViewDesc::new(desc.body_rect(), Vec2::new(0.0, content));
        self.scroll.step_with_policy(&view, dt, policy)
    }

    #[must_use]
    pub fn window(&self, desc: &TableDesc, row_count: usize) -> RowWindow {
        if row_count == 0 || desc.body_height() <= 0.0 {
            return RowWindow { first: 0, last: 0 };
        }
        let row_height = desc.row_height.max(1.0);
        let offset = self.scroll.target().y.max(0.0);
        let first = (offset / row_height).floor() as usize;
        let first = first.min(row_count.saturating_sub(1));
        let rows = (desc.body_height() / row_height).ceil().max(1.0) as usize;
        RowWindow {
            first,
            last: (first + rows).min(row_count),
        }
    }

    #[must_use]
    pub fn sort(&self) -> Option<(usize, SortDir)> {
        self.sort
    }

    pub fn sort_by(&mut self, column: usize) -> Option<(usize, SortDir)> {
        self.sort = match self.sort {
            Some((active, direction)) if active == column => Some((column, direction.flip())),
            _ => Some((column, SortDir::Ascending)),
        };
        self.sort
    }

    #[must_use]
    pub fn selected(&self) -> &FxHashSet<usize> {
        &self.selected
    }

    #[must_use]
    pub fn is_selected(&self, row: usize) -> bool {
        self.selected.contains(&row)
    }

    pub fn select_row(&mut self, row: usize) {
        self.selected.clear();
        self.selected.insert(row);
    }

    pub fn toggle_row(&mut self, row: usize) {
        if !self.selected.remove(&row) {
            self.selected.insert(row);
        }
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    #[must_use]
    pub fn column_width(&self, desc: &TableDesc, index: usize) -> f32 {
        self.widths
            .get(index)
            .copied()
            .or_else(|| desc.columns.get(index).map(|column| column.width))
            .unwrap_or(0.0)
    }

    pub fn begin_resize(&mut self, index: usize, x: f32, width: f32) {
        self.resizing = Some((index, x, width));
    }

    pub fn resize_to(&mut self, desc: &TableDesc, x: f32) -> bool {
        let Some((index, origin, width)) = self.resizing else {
            return false;
        };
        let min = desc
            .columns
            .get(index)
            .map_or(16.0, |column| column.min_width);
        let next = (width + x - origin).max(min);
        if self.widths.len() <= index {
            self.widths.resize(index + 1, 0.0);
            for (slot, column) in self.widths.iter_mut().zip(&desc.columns) {
                if *slot <= 0.0 {
                    *slot = column.width;
                }
            }
        }
        let changed = (self.widths[index] - next).abs() > f32::EPSILON;
        self.widths[index] = next;
        changed
    }

    pub fn end_resize(&mut self) {
        self.resizing = None;
    }

    #[must_use]
    pub fn is_resizing(&self) -> bool {
        self.resizing.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableTokens {
    pub header: Token,
    pub header_text: Token,
    pub row: Token,
    pub row_alt: Token,
    pub selected: Token,
    pub rule: Token,
    pub frozen_rule: Token,
    pub text: Token,
}

impl TableTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            header: Token::HEADER_BG,
            header_text: Token::TEXT_SECONDARY,
            row: Token::NONE,
            row_alt: Token::CONTROL_FILL,
            selected: Token::HOVER,
            rule: Token::DIVIDER,
            frozen_rule: Token::OUTLINE_STRONG,
            text: Token::TEXT_PRIMARY,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TableRow<'a> {
    pub index: usize,
    pub glyphs: &'a [GlyphQuad],
}

#[must_use]
pub fn emit_table(
    node: u64,
    desc: &TableDesc,
    state: &TableState,
    rows: &[TableRow<'_>],
    header_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let tokens = TableTokens::standard();
    let mut primitives = Vec::with_capacity(6 + rows.len() * 4 + header_glyphs.len());
    let mut payloads = Vec::with_capacity(rows.len() + header_glyphs.len());

    if desc.show_border {
        primitives.push(outlined(
            desc.rect,
            0.0,
            Token::NONE,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            desc.z,
        ));
    }

    let header_fill = if desc.show_border {
        Token::HOVER
    } else {
        tokens.header
    };
    let header_bg_rect = if desc.show_border {
        Rect::new(
            desc.rect.origin.x + 1.0,
            desc.rect.origin.y + 1.0,
            (desc.rect.size.x - 2.0).max(0.0),
            (desc.header_height - 1.0).max(0.0),
        )
    } else {
        desc.header_rect()
    };
    primitives.push(surface(
        header_bg_rect,
        if desc.show_border { 0.0 } else { 4.0 },
        header_fill,
        desc.z,
    ));
    primitives.push(line(
        Rect::new(
            desc.rect.origin.x,
            desc.rect.origin.y + desc.header_height,
            desc.rect.size.x,
            1.0,
        ),
        tokens.rule,
        desc.z + 1,
    ));
    if desc.show_border {
        if desc.gutter_width > 0.0 {
            let gx = desc.rect.origin.x + desc.gutter_width;
            if gx < desc.rect.max().x - 1.0 {
                primitives.push(line(
                    Rect::new(
                        gx,
                        desc.rect.origin.y + 1.0,
                        1.0,
                        (desc.header_height - 1.0).max(0.0),
                    ),
                    tokens.rule,
                    desc.z + 1,
                ));
            }
        }
        for col_idx in 0..desc.columns.len() {
            let sep_x = desc.rect.origin.x + desc.column_x(col_idx) + desc.columns[col_idx].width;
            if sep_x < desc.rect.max().x - 1.0 {
                primitives.push(line(
                    Rect::new(
                        sep_x,
                        desc.rect.origin.y + 1.0,
                        1.0,
                        (desc.header_height - 1.0).max(0.0),
                    ),
                    tokens.rule,
                    desc.z + 1,
                ));
            }
        }
    }
    glyphs(
        header_glyphs,
        if desc.show_border {
            Token::TEXT_PRIMARY
        } else {
            tokens.header_text
        },
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let body = desc.body_rect();
    for row in rows {
        let rect = desc.row_rect(row.index, state.offset());
        if rect.origin.y + rect.size.y <= body.origin.y || rect.origin.y >= body.max().y {
            continue;
        }
        let clipped_h = (body.max().y - rect.origin.y).min(rect.size.y).max(0.0);
        let draw_rect = Rect::new(rect.origin.x, rect.origin.y, rect.size.x, clipped_h);
        let base = if desc.striped && row.index % 2 == 1 {
            tokens.row_alt
        } else {
            tokens.row
        };
        primitives.push(surface(draw_rect, 0.0, base, desc.z));
        if state.is_selected(row.index) {
            if desc.gutter_width > 0.0 {
                let sel_rect = Rect::new(
                    draw_rect.origin.x + 1.0,
                    draw_rect.origin.y + 1.0,
                    (draw_rect.size.x - 2.0).max(0.0),
                    (draw_rect.size.y - 2.0).max(0.0),
                );
                primitives.push(surface(sel_rect, 0.0, tokens.selected, desc.z + 1));
                let pill_h = 16.0_f32.min((draw_rect.size.y - 6.0).max(0.0));
                let pill_y = draw_rect.origin.y + (draw_rect.size.y - pill_h) * 0.5;
                let pill_color = if control.disabled {
                    Token::SLIDER_THUMB_DISABLED
                } else {
                    Token::PRIMARY
                };
                primitives.push(surface(
                    Rect::new(draw_rect.origin.x + 3.0, pill_y, 3.0, pill_h),
                    1.5,
                    pill_color,
                    desc.z + 2,
                ));
            } else {
                primitives.push(surface(draw_rect, 0.0, tokens.selected, desc.z + 1));
            }
        }
        if rect.max().y <= body.max().y {
            primitives.push(line(
                Rect::new(rect.origin.x, rect.max().y - 1.0, rect.size.x, 1.0),
                tokens.rule,
                desc.z + 2,
            ));
        }
        glyphs(
            row.glyphs,
            tokens.text,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    if let Some(edge) = desc.frozen_edge() {
        primitives.push(line(
            Rect::new(
                desc.rect.origin.x + edge,
                desc.rect.origin.y,
                1.0,
                desc.rect.size.y,
            ),
            tokens.frozen_rule,
            desc.z + 4,
        ));
    }

    let focus_visual =
        (control.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, 0.0));

    let inferred_rows = rows
        .iter()
        .map(|row| row.index.saturating_add(1))
        .max()
        .unwrap_or(0)
        .max(rows.len());
    let total_rows = state.total_rows.max(inferred_rows);
    let mut bar = state.scrollbar_desc(desc, total_rows);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let bar_out = emit_scrollbar(node, &bar);
    primitives.extend(bar_out.output.primitives);

    let grid_label = if desc.label.trim().is_empty() {
        "Table".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::Grid, grid_label, desc.rect)
        .clickable()
        .with_size_of_set(rows.len());
    a11y.description = format!("{} × {} grid", rows.len(), desc.columns.len());
    a11y.disabled = control.disabled;
    if let Some(active_row) = state
        .selected
        .iter()
        .next()
        .copied()
        .filter(|&i| i < rows.len())
    {
        a11y = a11y.with_active_descendant(table_row_node(node, active_row));
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rect)
                .with_cursor(CursorKind::Default),
        ),
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out.scroll_areas
        .push(crate::scroll::ScrollableArea::from_scrollbar_desc(
            node,
            &bar,
            crate::scroll::ScrollPersistence::Ephemeral,
        ));

    if !control.disabled {
        let mut col_x = desc.rect.origin.x + desc.gutter_width;
        let header_y = desc.rect.origin.y;
        let header_h = desc.header_height;
        for (col_idx, col) in desc.columns.iter().enumerate() {
            let w = col.width;
            let header_r = Rect::new(col_x, header_y, (w - 4.0).max(4.0), header_h);
            let h_key = column_header_node(node, col_idx);
            let col_title = if col.title.trim().is_empty() {
                format!("Column {}", col_idx + 1)
            } else {
                col.title.clone()
            };
            let mut header_a11y = A11yNode::new(Role::ColumnHeader, col_title.clone(), header_r)
                .clickable()
                .with_position_in_set(col_idx + 1, desc.columns.len());
            if let Some((sorted_col, dir)) = state.sort
                && sorted_col == col_idx
            {
                let dir_text = match dir {
                    SortDir::Ascending => "Sorted ascending",
                    SortDir::Descending => "Sorted descending",
                };
                header_a11y = header_a11y.with_description(dir_text);
            }
            out.with_sub_control(
                h_key,
                HitRegion::new(h_key, CONTROL_LAYER, u32::from(desc.z) + 2, header_r)
                    .with_cursor(CursorKind::Pointer),
                header_a11y,
                false,
            );
            let resize_r = Rect::new(col_x + w - 4.0, header_y, 8.0, header_h);
            let r_key = column_resize_node(node, col_idx);
            let splitter_a11y =
                A11yNode::new(Role::Splitter, format!("Resize {col_title}"), resize_r)
                    .with_focusable(true)
                    .with_actions(A11yActions::from_iter([
                        A11yAction::Focus,
                        A11yAction::Increment,
                        A11yAction::Decrement,
                    ]));
            out.with_sub_control(
                r_key,
                HitRegion::new(r_key, CONTROL_LAYER, u32::from(desc.z) + 3, resize_r)
                    .with_cursor(CursorKind::ResizeEastWest),
                splitter_a11y,
                false,
            );
            col_x += w;
        }
        for row in rows {
            let rect = desc.row_rect(row.index, state.offset());
            if rect.origin.y + rect.size.y <= desc.body_rect().origin.y
                || rect.origin.y >= desc.body_rect().max().y
            {
                continue;
            }
            let row_key = table_row_node(node, row.index);
            let mut row_a11y = A11yNode::new(Role::Row, format!("Row {}", row.index + 1), rect)
                .clickable()
                .with_position_in_set(row.index + 1, rows.len());
            row_a11y.selected = state.is_selected(row.index);
            out.with_sub_control(
                row_key,
                HitRegion::new(row_key, CONTROL_LAYER, u32::from(desc.z) + 1, rect)
                    .with_cursor(CursorKind::Pointer),
                row_a11y,
                false,
            );
        }
        for hit in bar_out.hits {
            out.sub_hits.push(hit);
        }
    }

    out
}

#[must_use]
pub const fn column_header_node(base: u64, col: usize) -> u64 {
    base ^ (0x5442_4800_u64 | (col as u64 + 1))
}

#[must_use]
pub const fn column_resize_node(base: u64, col: usize) -> u64 {
    base ^ (0x5442_5200_u64 | (col as u64 + 1))
}

#[must_use]
pub const fn table_row_node(base: u64, index: usize) -> u64 {
    base ^ (0x5442_5700_u64 | (index as u64 + 1))
}

fn line(rect: Rect, color: Token, z: u16) -> GpuPrimitiveInstance {
    instance(
        rect,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    )
}

impl crate::skeleton::SkeletonDerivable for TableDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let columns = self
            .columns
            .iter()
            .enumerate()
            .map(|(idx, col)| {
                let hint = match col.align {
                    AlignX::End => crate::skeleton::ColumnSkeletonHint::TextRight,
                    AlignX::Start | AlignX::Center => {
                        if idx == 0 {
                            crate::skeleton::ColumnSkeletonHint::IconAndLabel
                        } else {
                            crate::skeleton::ColumnSkeletonHint::TextLeft
                        }
                    }
                };
                crate::skeleton::SkeletonColumnSpec::new(col.width, hint)
            })
            .collect();
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(self.row_height);
        let leading_checkbox_width = if self.gutter_width.is_finite() && self.gutter_width > 0.0 {
            self.gutter_width
        } else {
            0.0
        };
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height: self.header_height,
            row_height,
            leading_checkbox_width,
            show_header: viewport.show_header.unwrap_or(true),
            gap: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WidgetHarness;

    fn desc() -> TableDesc {
        TableDesc::new(
            Rect::new(0.0, 0.0, 320.0, 200.0),
            vec![
                ColumnSpec::new("Name", 160.0),
                ColumnSpec::new("Size", 80.0).right_aligned(),
                ColumnSpec::new("Date", 80.0),
            ],
        )
        .with_label("Files")
    }

    impl crate::WidgetDesc for TableDesc {
        fn rect(&self) -> Rect {
            self.rect
        }

        fn key(&self) -> u64 {
            7
        }

        fn emit(&self, state: ControlState, glyphs: &mut [GlyphQuad]) -> WidgetOutput {
            emit_table(7, self, &TableState::new(), &[], glyphs, state)
        }
    }

    #[test]
    fn columns_are_laid_out_end_to_end() {
        let desc = desc();
        assert_eq!(desc.total_width(), 320.0);
        assert_eq!(desc.column_x(0), 0.0);
        assert_eq!(desc.column_x(1), 160.0);
        assert_eq!(desc.column_rect(2).unwrap().origin.x, 240.0);
    }

    #[test]
    fn the_window_follows_the_scroll_offset() {
        let desc = desc();
        let mut state = TableState::new();
        assert_eq!(state.window(&desc, 100), RowWindow { first: 0, last: 6 });
        state.scroll_by(&desc, 100, 10.0 * desc.row_height);
        let window = state.window(&desc, 100);
        assert_eq!(window.first, 10);
        assert_eq!(window.last, 16);
    }

    #[test]
    fn sorting_toggles_direction() {
        let mut state = TableState::new();
        assert_eq!(state.sort(), None);
        assert_eq!(state.sort_by(1), Some((1, SortDir::Ascending)));
        assert_eq!(state.sort_by(1), Some((1, SortDir::Descending)));
        assert_eq!(state.sort_by(2), Some((2, SortDir::Ascending)));
    }

    #[test]
    fn selection_is_exclusive_or_toggleable() {
        let mut state = TableState::new();
        state.select_row(3);
        assert!(state.is_selected(3));
        state.toggle_row(4);
        assert_eq!(state.selected().len(), 2);
        state.select_row(5);
        assert_eq!(state.selected().len(), 1);
        assert!(state.is_selected(5));
    }

    #[test]
    fn resizing_respects_the_minimum_width() {
        let desc = desc();
        let mut state = TableState::new();
        state.begin_resize(0, 160.0, 160.0);
        assert!(state.resize_to(&desc, 190.0));
        assert_eq!(state.column_width(&desc, 0), 190.0);
        state.end_resize();
        assert!(!state.is_resizing());
        state.begin_resize(0, 0.0, 190.0);
        state.resize_to(&desc, -500.0);
        assert_eq!(state.column_width(&desc, 0), 48.0);
    }

    #[test]
    fn the_frozen_edge_sits_after_the_last_frozen_column() {
        let desc = TableDesc::new(
            Rect::new(0.0, 0.0, 300.0, 100.0),
            vec![
                ColumnSpec::new("A", 100.0).frozen(),
                ColumnSpec::new("B", 100.0).frozen(),
                ColumnSpec::new("C", 100.0),
            ],
        );
        assert_eq!(desc.frozen_edge(), Some(200.0));
    }

    #[test]
    fn the_emitter_reports_a_grid_and_paints_rows() {
        let desc = desc();
        let state = TableState::new();
        let row = [TableRow {
            index: 0,
            glyphs: &[],
        }];
        let output = emit_table(7, &desc, &state, &row, &[], ControlState::default());
        let a11y = output.a11y.expect("grid");
        assert_eq!(a11y.role, Role::Grid);
        assert_eq!(a11y.description, "1 × 3 grid");
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Default))
        );
        let harness = WidgetHarness::new(desc.clone(), Vec::new());
        assert!(!harness.output.primitives.is_empty());
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let state = TableState::new();
        let row = [TableRow {
            index: 0,
            glyphs: &[],
        }];
        let mut counts = Vec::new();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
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
                        let output = emit_table(7, &desc, &state, &row, &[], control);
                        counts.push(output.primitives.len());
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
    fn table_overlay_scrollbar_stays_in_body_rect_and_emits_only_on_overflow() {
        use crate::scroll::{
            SCROLLBAR_THUMB_IDLE_WIDTH, SCROLLBAR_THUMB_WIDTH, ScrollbarAxis, scrollbar_thumb_node,
            scrollbar_track_node,
        };

        let desc = desc();
        let node = 7u64;
        let thumb_node = scrollbar_thumb_node(node, ScrollbarAxis::Vertical);
        let track_node = scrollbar_track_node(node, ScrollbarAxis::Vertical);

        let short_rows = [
            TableRow {
                index: 0,
                glyphs: &[],
            },
            TableRow {
                index: 1,
                glyphs: &[],
            },
        ];
        let short_state = TableState::new();
        let short_out = emit_table(
            node,
            &desc,
            &short_state,
            &short_rows,
            &[],
            ControlState::default(),
        );
        assert!(
            !short_out
                .sub_hits
                .iter()
                .any(|h| h.node == thumb_node || h.node == track_node)
        );

        let tall_rows: Vec<TableRow<'_>> = (0..20)
            .map(|index| TableRow { index, glyphs: &[] })
            .collect();
        let mut tall_state = TableState::new();
        let idle_out = emit_table(
            node,
            &desc,
            &tall_state,
            &tall_rows,
            &[],
            ControlState::default(),
        );
        let track_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == track_node)
            .expect("table vertical track hit");
        let thumb_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == thumb_node)
            .expect("table vertical thumb hit");
        assert!(track_hit.bounds.origin.y >= desc.header_rect().max().y);
        assert!(desc.body_rect().contains_rect(&track_hit.bounds));
        assert!(desc.body_rect().contains_rect(&thumb_hit.bounds));

        let n = idle_out.primitives.len();
        assert_eq!(idle_out.primitives[n - 2].opacity(), 0.0);
        assert!((idle_out.primitives[n - 1].size[0] - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01);

        tall_state.set_scrollbar_hovered(true);
        let hovered_out = emit_table(
            node,
            &desc,
            &tall_state,
            &tall_rows,
            &[],
            ControlState::default(),
        );
        assert_eq!(hovered_out.primitives.len(), n);
        assert!(hovered_out.primitives[n - 2].opacity() > 0.0);
        assert!((hovered_out.primitives[n - 1].size[0] - SCROLLBAR_THUMB_WIDTH).abs() < 0.01);

        let track_click = Vec2::new(track_hit.bounds.center().x, track_hit.bounds.max().y - 4.0);
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            20,
            ScrollPointerEvent::Press(track_click)
        ));
        assert!(tall_state.scroll().target().y > 0.0);

        let cur_thumb = tall_state.scrollbar_desc(&desc, 20).thumb_rect();
        let drag_start = cur_thumb.center();
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            20,
            ScrollPointerEvent::Press(drag_start)
        ));
        assert!(tall_state.is_dragging_scrollbar());
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            20,
            ScrollPointerEvent::Drag(Vec2::new(drag_start.x, drag_start.y + 36.0))
        ));
        assert!(tall_state.offset() > 0.0);
        assert!(tall_state.reduce_scrollbar_pointer(&desc, 20, ScrollPointerEvent::Release));
        assert!(!tall_state.is_dragging_scrollbar());
    }
}
