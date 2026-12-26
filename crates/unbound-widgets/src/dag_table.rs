use std::f32::consts::TAU;
use std::ops::Range;

use accesskit::Role;
use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_dag_layout::{
    DagEdgeSegment, DagNodeGlyph, DagNodeId, DagRowLayout, EdgeStyle, LaneColorSlot, LaneIndex,
};
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{SurfaceOverride, SurfaceStyle, Token};

use crate::primitive::{
    arc_stroke, circle, dashed_line_stroke, glyphs_with_opacity, polyline_stroke,
    quad_bezier_stroke, surface,
};
use crate::scroll::{
    ScrollBarDesc, ScrollPersistence, ScrollState, ScrollViewDesc, ScrollableArea, emit_scrollbar,
};
use crate::surface_chrome::SurfaceChrome;
use crate::switch::CONTROL_LAYER;
use crate::table::ColumnSpec;
use crate::virtual_views::FixedVirtualList;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const DAG_ROW_HEIGHT_BALANCED: f32 = 32.0;
pub const DAG_ROW_HEIGHT_COMPACT: f32 = 28.0;
pub const DAG_LANE_PITCH_BALANCED: f32 = 14.0;
pub const DAG_LANE_PITCH_COMPACT: f32 = 12.0;
pub const DAG_STROKE_WIDTH_STANDARD: f32 = 2.0;
pub const DAG_STROKE_WIDTH_HIGH_CONTRAST: f32 = 2.5;
pub const DAG_NODE_RADIUS_STANDARD: f32 = 3.5;
pub const DAG_LANE_COLUMN_AUTO_MAX_WIDTH: f32 = 240.0;
pub const DAG_LANE_COLUMN_MIN_WIDTH: f32 = 48.0;
pub const DAG_LANE_COLUMN_PADDING_X: f32 = 12.0;
pub const DAG_ROW_CHROME_PRIMITIVE_COUNT: usize = 4;

const DAG_LANE_RESIZE_HIT_MASK: u64 = 0xDA60_0000_0000_0001;
const DAG_ROW_HIT_BASE_MASK: u64 = 0xDA61_0000_0000_0000;

#[must_use]
pub const fn dag_lane_resize_node(owner: u64) -> u64 {
    owner ^ DAG_LANE_RESIZE_HIT_MASK
}

#[must_use]
pub const fn dag_row_node(owner: u64, row_index: usize) -> u64 {
    owner ^ DAG_ROW_HIT_BASE_MASK ^ (row_index as u64)
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DagTableDensity {
    #[default]
    Balanced,
    Compact,
}

impl DagTableDensity {
    #[must_use]
    pub const fn row_height(self) -> f32 {
        match self {
            Self::Balanced => DAG_ROW_HEIGHT_BALANCED,
            Self::Compact => DAG_ROW_HEIGHT_COMPACT,
        }
    }

    #[must_use]
    pub const fn lane_pitch(self) -> f32 {
        match self {
            Self::Balanced => DAG_LANE_PITCH_BALANCED,
            Self::Compact => DAG_LANE_PITCH_COMPACT,
        }
    }

    #[must_use]
    pub const fn node_radius(self) -> f32 {
        DAG_NODE_RADIUS_STANDARD
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SelectionMode {
    Single,
    #[default]
    Extended,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RowEmphasis {
    #[default]
    Normal,
    Bold,
    Muted,
}

impl RowEmphasis {
    #[must_use]
    pub const fn text_token(self) -> Token {
        match self {
            Self::Normal | Self::Bold => Token::TEXT_PRIMARY,
            Self::Muted => Token::TEXT_SECONDARY,
        }
    }

    #[must_use]
    pub const fn text_opacity(self) -> f32 {
        match self {
            Self::Normal | Self::Bold => 1.0,
            Self::Muted => 0.72,
        }
    }

    #[must_use]
    pub const fn is_bold(self) -> bool {
        matches!(self, Self::Bold)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SelectionModifiers {
    pub primary: bool,
    pub shift: bool,
}

impl SelectionModifiers {
    pub const NONE: Self = Self {
        primary: false,
        shift: false,
    };

    pub const PRIMARY: Self = Self {
        primary: true,
        shift: false,
    };

    pub const SHIFT: Self = Self {
        primary: false,
        shift: true,
    };
}

#[derive(Clone, Debug, PartialEq)]
pub enum DagTableEvent {
    RowClicked {
        row_index: usize,
        node_id: DagNodeId,
    },
    RowDoubleClicked {
        row_index: usize,
        node_id: DagNodeId,
    },
    SelectionChanged {
        selected: Vec<DagNodeId>,
        focused: Option<DagNodeId>,
    },
    RowContextMenuRequested {
        row_index: usize,
        node_id: DagNodeId,
        position: Vec2,
    },
    RowHoverChanged {
        hovered: Option<DagNodeId>,
    },
    ScrollNearEnd {
        visible_end: usize,
        total_rows: usize,
        remaining_rows: usize,
    },
}

#[must_use]
pub fn recommended_lane_column_width(
    max_lanes: u16,
    density: DagTableDensity,
    viewport_width: f32,
) -> f32 {
    if !viewport_width.is_finite() || viewport_width <= 0.0 {
        return 0.0;
    }
    let cap = (viewport_width / 3.0).min(DAG_LANE_COLUMN_AUTO_MAX_WIDTH);
    let lanes = f32::from(max_lanes.max(1));
    let natural = DAG_LANE_COLUMN_PADDING_X * 2.0 + lanes * density.lane_pitch();
    natural.clamp(DAG_LANE_COLUMN_MIN_WIDTH.min(cap), cap)
}

#[derive(Clone, Debug, PartialEq)]
pub struct DagTableDesc {
    pub rect: Rect,
    pub label: String,
    pub lane_column_title: String,
    pub data_columns: Vec<ColumnSpec>,
    pub density: DagTableDensity,
    pub header_height: f32,
    pub lane_column_min_width: f32,
    pub lane_column_max_width: f32,
    pub scroll_persistence: ScrollPersistence,
    pub selection_mode: SelectionMode,
    pub high_contrast: bool,
    pub transparent_background: bool,
    pub near_end_threshold_rows: usize,
    pub overscan_rows: usize,
    pub z: u16,
}

impl DagTableDesc {
    #[must_use]
    pub fn new(
        rect: Rect,
        data_columns: Vec<ColumnSpec>,
        scroll_persistence: ScrollPersistence,
    ) -> Self {
        Self {
            rect,
            label: String::new(),
            lane_column_title: "Graph".to_owned(),
            data_columns,
            density: DagTableDensity::Balanced,
            header_height: 32.0,
            lane_column_min_width: DAG_LANE_COLUMN_MIN_WIDTH,
            lane_column_max_width: 480.0,
            scroll_persistence,
            selection_mode: SelectionMode::Extended,
            high_contrast: false,
            transparent_background: false,
            near_end_threshold_rows: 20,
            overscan_rows: 2,
            z: 640,
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn with_lane_column_title(mut self, title: impl Into<String>) -> Self {
        self.lane_column_title = title.into();
        self
    }

    #[must_use]
    pub const fn with_density(mut self, density: DagTableDensity) -> Self {
        self.density = density;
        self
    }

    #[must_use]
    pub const fn with_selection_mode(mut self, mode: SelectionMode) -> Self {
        self.selection_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_high_contrast(mut self, high_contrast: bool) -> Self {
        self.high_contrast = high_contrast;
        self
    }

    #[must_use]
    pub const fn with_transparent_background(mut self, transparent: bool) -> Self {
        self.transparent_background = transparent;
        self
    }

    #[must_use]
    pub const fn with_near_end_threshold_rows(mut self, rows: usize) -> Self {
        self.near_end_threshold_rows = rows;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn stroke_width(&self) -> f32 {
        if self.high_contrast {
            DAG_STROKE_WIDTH_HIGH_CONTRAST
        } else {
            DAG_STROKE_WIDTH_STANDARD
        }
    }

    #[must_use]
    pub const fn row_height(&self) -> f32 {
        self.density.row_height()
    }

    #[must_use]
    pub fn header_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.size.x,
            self.header_height.min(self.rect.size.y).max(0.0),
        )
    }

    #[must_use]
    pub fn body_rect(&self) -> Rect {
        let header_h = self.header_height.min(self.rect.size.y).max(0.0);
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + header_h,
            self.rect.size.x,
            (self.rect.size.y - header_h).max(0.0),
        )
    }

    #[must_use]
    pub fn virtual_list(&self, total_rows: usize) -> FixedVirtualList {
        FixedVirtualList::new(total_rows, self.row_height())
    }

    #[must_use]
    pub fn row_rect(&self, row_index: usize, scroll_y_f64: f64) -> Rect {
        let body = self.body_rect();
        let vlist = self.virtual_list(row_index.saturating_add(1));
        let top = f64::from(body.origin.y) + vlist.item_offset_f64(row_index) - scroll_y_f64;
        Rect::new(body.origin.x, top as f32, body.size.x, self.row_height())
    }

    #[must_use]
    pub fn lane_column_body_rect(&self, lane_col_width: f32) -> Rect {
        let body = self.body_rect();
        let w = lane_col_width.clamp(0.0, body.size.x);
        Rect::new(body.origin.x, body.origin.y, w, body.size.y)
    }

    #[must_use]
    pub fn lane_cell_rect(&self, row_index: usize, scroll_y_f64: f64, lane_col_width: f32) -> Rect {
        let row = self.row_rect(row_index, scroll_y_f64);
        let w = lane_col_width.clamp(0.0, row.size.x);
        Rect::new(row.origin.x, row.origin.y, w, row.size.y)
    }

    #[must_use]
    pub fn data_cell_rect(
        &self,
        row_index: usize,
        data_col_index: usize,
        scroll_y_f64: f64,
        lane_col_width: f32,
    ) -> Option<Rect> {
        let col = self.data_columns.get(data_col_index)?;
        let row = self.row_rect(row_index, scroll_y_f64);
        let prefix_w: f32 = self.data_columns[..data_col_index]
            .iter()
            .map(|spec| spec.width)
            .sum();
        let x = row.origin.x + lane_col_width.clamp(0.0, row.size.x) + prefix_w;
        Some(Rect::new(x, row.origin.y, col.width, row.size.y))
    }

    #[must_use]
    pub fn effective_columns(&self, lane_col_width: f32) -> Vec<ColumnSpec> {
        let mut cols = Vec::with_capacity(1 + self.data_columns.len());
        let mut lane_col = ColumnSpec::new(self.lane_column_title.clone(), lane_col_width)
            .frozen()
            .min_width(self.lane_column_min_width);
        lane_col.sortable = false;
        cols.push(lane_col);
        cols.extend(self.data_columns.iter().cloned());
        cols
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DagTableRow<'a> {
    pub index: usize,
    pub layout: &'a DagRowLayout,
    pub emphasis: RowEmphasis,
    pub cell_glyphs: &'a [GlyphQuad],
}

#[derive(Clone, Debug)]
pub struct DagTableState {
    scroll: ScrollState,
    scroll_y_f64: f64,
    selected: FxHashSet<DagNodeId>,
    anchor: Option<DagNodeId>,
    focused: Option<DagNodeId>,
    hovered: Option<DagNodeId>,
    lane_column_width_override: Option<f32>,
    lane_resize_drag: Option<(f32, f32)>,
    lane_scroll_x: f32,
    total_rows: usize,
    near_end_notified_total: Option<usize>,
}

impl Default for DagTableState {
    fn default() -> Self {
        Self::new()
    }
}

impl DagTableState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            scroll: ScrollState::new(),
            scroll_y_f64: 0.0,
            selected: FxHashSet::default(),
            anchor: None,
            focused: None,
            hovered: None,
            lane_column_width_override: None,
            lane_resize_drag: None,
            lane_scroll_x: 0.0,
            total_rows: 0,
            near_end_notified_total: None,
        }
    }

    #[must_use]
    pub const fn scroll_state(&self) -> &ScrollState {
        &self.scroll
    }

    #[must_use]
    pub const fn scroll_y_f64(&self) -> f64 {
        self.scroll_y_f64
    }

    #[must_use]
    pub fn visible_range(&self, desc: &DagTableDesc, total_rows: usize) -> Range<usize> {
        let body_h = f64::from(desc.body_rect().size.y);
        desc.virtual_list(total_rows).visible_range_f64(
            self.scroll_y_f64,
            body_h,
            desc.overscan_rows,
        )
    }

    #[must_use]
    pub fn lane_column_width(&self, desc: &DagTableDesc, max_lanes: u16) -> f32 {
        if let Some(override_w) = self.lane_column_width_override {
            override_w.clamp(desc.lane_column_min_width, desc.lane_column_max_width)
        } else {
            recommended_lane_column_width(max_lanes, desc.density, desc.rect.size.x)
        }
    }

    pub fn begin_lane_resize(&mut self, pointer_x: f32, current_width: f32) {
        self.lane_resize_drag = Some((pointer_x, current_width));
    }

    pub fn update_lane_resize(&mut self, desc: &DagTableDesc, pointer_x: f32) -> bool {
        let Some((origin_x, start_w)) = self.lane_resize_drag else {
            return false;
        };
        let next = (start_w + pointer_x - origin_x)
            .clamp(desc.lane_column_min_width, desc.lane_column_max_width);
        let changed = self
            .lane_column_width_override
            .is_none_or(|prev| (prev - next).abs() > f32::EPSILON);
        self.lane_column_width_override = Some(next);
        changed
    }

    pub fn end_lane_resize(&mut self) {
        self.lane_resize_drag = None;
    }

    pub fn reset_lane_column_width(&mut self) {
        self.lane_column_width_override = None;
    }

    #[must_use]
    pub const fn is_resizing_lane_column(&self) -> bool {
        self.lane_resize_drag.is_some()
    }

    pub fn set_lane_scroll_x(&mut self, offset_x: f32) {
        self.lane_scroll_x = if offset_x.is_finite() {
            offset_x.max(0.0)
        } else {
            0.0
        };
    }

    #[must_use]
    pub const fn lane_scroll_x(&self) -> f32 {
        self.lane_scroll_x
    }

    #[must_use]
    pub const fn selected(&self) -> &FxHashSet<DagNodeId> {
        &self.selected
    }

    #[must_use]
    pub fn is_selected(&self, id: DagNodeId) -> bool {
        self.selected.contains(&id)
    }

    #[must_use]
    pub const fn focused(&self) -> Option<DagNodeId> {
        self.focused
    }

    #[must_use]
    pub const fn hovered(&self) -> Option<DagNodeId> {
        self.hovered
    }

    #[must_use]
    pub const fn anchor(&self) -> Option<DagNodeId> {
        self.anchor
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    pub fn scroll_by_f64(
        &mut self,
        desc: &DagTableDesc,
        total_rows: usize,
        delta_y: f64,
    ) -> Option<DagTableEvent> {
        self.jump_to_offset_f64(desc, total_rows, self.scroll_y_f64 + delta_y)
    }

    pub fn jump_to_offset_f64(
        &mut self,
        desc: &DagTableDesc,
        total_rows: usize,
        offset_y: f64,
    ) -> Option<DagTableEvent> {
        self.total_rows = total_rows;
        let body = desc.body_rect();
        let vlist = desc.virtual_list(total_rows);
        let total_h = vlist.total_height_f64();
        let max_scroll = (total_h - f64::from(body.size.y)).max(0.0);
        let clamped = if offset_y.is_finite() {
            offset_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        self.scroll_y_f64 = clamped;

        let view = ScrollViewDesc::new(body, Vec2::new(body.size.x, total_h as f32));
        self.scroll.jump_to(&view, Vec2::new(0.0, clamped as f32));

        self.check_scroll_near_end(desc, total_rows)
    }

    fn check_scroll_near_end(
        &mut self,
        desc: &DagTableDesc,
        total_rows: usize,
    ) -> Option<DagTableEvent> {
        if total_rows == 0 {
            self.near_end_notified_total = None;
            return None;
        }
        let visible = self.visible_range(desc, total_rows);
        let remaining = total_rows.saturating_sub(visible.end);
        if remaining <= desc.near_end_threshold_rows {
            if self.near_end_notified_total != Some(total_rows) {
                self.near_end_notified_total = Some(total_rows);
                return Some(DagTableEvent::ScrollNearEnd {
                    visible_end: visible.end,
                    total_rows,
                    remaining_rows: remaining,
                });
            }
        } else {
            self.near_end_notified_total = None;
        }
        None
    }

    pub fn set_hovered(&mut self, hovered: Option<DagNodeId>) -> Option<DagTableEvent> {
        if self.hovered == hovered {
            return None;
        }
        self.hovered = hovered;
        Some(DagTableEvent::RowHoverChanged { hovered })
    }

    fn ordered_selection(&self, ordered_ids: &[DagNodeId]) -> Vec<DagNodeId> {
        ordered_ids
            .iter()
            .copied()
            .filter(|id| self.selected.contains(id))
            .collect()
    }

    pub fn click_row(
        &mut self,
        ordered_ids: &[DagNodeId],
        row_index: usize,
        modifiers: SelectionModifiers,
        mode: SelectionMode,
    ) -> Vec<DagTableEvent> {
        let Some(&node_id) = ordered_ids.get(row_index) else {
            return Vec::new();
        };

        let prev_selected = self.selected.clone();
        let prev_focused = self.focused;

        match mode {
            SelectionMode::Single => {
                self.selected.clear();
                self.selected.insert(node_id);
                self.anchor = Some(node_id);
                self.focused = Some(node_id);
            }
            SelectionMode::Extended => {
                if modifiers.shift {
                    let anchor_idx = self
                        .anchor
                        .and_then(|aid| ordered_ids.iter().position(|&id| id == aid))
                        .unwrap_or(row_index);
                    let lo = anchor_idx.min(row_index);
                    let hi = anchor_idx.max(row_index);
                    if !modifiers.primary {
                        self.selected.clear();
                    }
                    for &id in &ordered_ids[lo..=hi] {
                        self.selected.insert(id);
                    }
                    self.focused = Some(node_id);
                    if self.anchor.is_none() {
                        self.anchor = Some(node_id);
                    }
                } else if modifiers.primary {
                    if !self.selected.remove(&node_id) {
                        self.selected.insert(node_id);
                    }
                    self.anchor = Some(node_id);
                    self.focused = Some(node_id);
                } else {
                    self.selected.clear();
                    self.selected.insert(node_id);
                    self.anchor = Some(node_id);
                    self.focused = Some(node_id);
                }
            }
        }

        let mut events = vec![DagTableEvent::RowClicked { row_index, node_id }];
        if self.selected != prev_selected || self.focused != prev_focused {
            events.push(DagTableEvent::SelectionChanged {
                selected: self.ordered_selection(ordered_ids),
                focused: self.focused,
            });
        }
        events
    }

    #[must_use]
    pub fn double_click_row(
        &mut self,
        ordered_ids: &[DagNodeId],
        row_index: usize,
    ) -> Option<DagTableEvent> {
        let &node_id = ordered_ids.get(row_index)?;
        self.focused = Some(node_id);
        Some(DagTableEvent::RowDoubleClicked { row_index, node_id })
    }

    pub fn context_menu_row(
        &mut self,
        ordered_ids: &[DagNodeId],
        row_index: usize,
        position: Vec2,
        mode: SelectionMode,
    ) -> Vec<DagTableEvent> {
        let Some(&node_id) = ordered_ids.get(row_index) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        if !self.selected.contains(&node_id) {
            let prev_selected = self.selected.clone();
            let prev_focused = self.focused;
            match mode {
                SelectionMode::Single | SelectionMode::Extended => {
                    self.selected.clear();
                    self.selected.insert(node_id);
                    self.anchor = Some(node_id);
                    self.focused = Some(node_id);
                }
            }
            if self.selected != prev_selected || self.focused != prev_focused {
                events.push(DagTableEvent::SelectionChanged {
                    selected: self.ordered_selection(ordered_ids),
                    focused: self.focused,
                });
            }
        }
        events.push(DagTableEvent::RowContextMenuRequested {
            row_index,
            node_id,
            position,
        });
        events
    }

    pub fn move_focus(
        &mut self,
        ordered_ids: &[DagNodeId],
        delta: isize,
        extend_selection: bool,
        mode: SelectionMode,
    ) -> Vec<DagTableEvent> {
        if ordered_ids.is_empty() {
            return Vec::new();
        }
        let current_idx = self
            .focused
            .and_then(|fid| ordered_ids.iter().position(|&id| id == fid))
            .unwrap_or(0);
        let max_idx = ordered_ids.len() - 1;
        let next_idx = if delta < 0 {
            current_idx.saturating_sub(delta.unsigned_abs())
        } else {
            current_idx.saturating_add(delta as usize).min(max_idx)
        };
        let target_id = ordered_ids[next_idx];

        let prev_selected = self.selected.clone();
        let prev_focused = self.focused;

        match (mode, extend_selection) {
            (SelectionMode::Extended, true) => {
                let anchor_idx = self
                    .anchor
                    .and_then(|aid| ordered_ids.iter().position(|&id| id == aid))
                    .unwrap_or(current_idx);
                if self.anchor.is_none() {
                    self.anchor = Some(ordered_ids[anchor_idx]);
                }
                let lo = anchor_idx.min(next_idx);
                let hi = anchor_idx.max(next_idx);
                self.selected.clear();
                for &id in &ordered_ids[lo..=hi] {
                    self.selected.insert(id);
                }
                self.focused = Some(target_id);
            }
            _ => {
                self.selected.clear();
                self.selected.insert(target_id);
                self.anchor = Some(target_id);
                self.focused = Some(target_id);
            }
        }

        if self.selected != prev_selected || self.focused != prev_focused {
            vec![DagTableEvent::SelectionChanged {
                selected: self.ordered_selection(ordered_ids),
                focused: self.focused,
            }]
        } else {
            Vec::new()
        }
    }

    #[must_use]
    pub fn scrollbar_desc(&self, desc: &DagTableDesc, total_rows: usize) -> ScrollBarDesc {
        let body = desc.body_rect();
        let total_h = desc.virtual_list(total_rows).total_height();
        ScrollBarDesc::vertical(body, total_h, self.scroll.offset().y)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MergedPassThroughRun {
    pub lane: LaneIndex,
    pub color: LaneColorSlot,
    pub style: EdgeStyle,
    pub start_row: usize,
    pub end_row: usize,
}

type RunKey = (LaneIndex, LaneColorSlot, EdgeStyle);

#[derive(Default, Debug)]
pub struct DagPassthroughScratch {
    active: FxHashMap<RunKey, (usize, usize)>,
    seen_this_row: FxHashSet<RunKey>,
}

impl DagPassthroughScratch {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

pub fn merge_passthrough_runs_into(
    rows: &[DagTableRow<'_>],
    scratch: &mut DagPassthroughScratch,
    out: &mut Vec<MergedPassThroughRun>,
) {
    scratch.active.clear();
    scratch.seen_this_row.clear();
    out.clear();
    let mut prev_row_index: Option<usize> = None;

    for row in rows {
        let contiguous = prev_row_index.is_some_and(|prev| row.index == prev + 1);
        if !contiguous {
            for ((lane, color, style), (start_row, end_row)) in scratch.active.drain() {
                out.push(MergedPassThroughRun {
                    lane,
                    color,
                    style,
                    start_row,
                    end_row,
                });
            }
        }

        scratch.seen_this_row.clear();
        for &seg in &row.layout.segments {
            if let DagEdgeSegment::PassThrough { lane, color, style } = seg {
                let key = (lane, color, style);
                scratch.seen_this_row.insert(key);
                scratch
                    .active
                    .entry(key)
                    .and_modify(|(_, end_row)| *end_row = row.index)
                    .or_insert((row.index, row.index));
            }
        }

        scratch
            .active
            .retain(|&(lane, color, style), &mut (start_row, end_row)| {
                if scratch.seen_this_row.contains(&(lane, color, style)) {
                    true
                } else {
                    out.push(MergedPassThroughRun {
                        lane,
                        color,
                        style,
                        start_row,
                        end_row,
                    });
                    false
                }
            });

        prev_row_index = Some(row.index);
    }

    for ((lane, color, style), (start_row, end_row)) in scratch.active.drain() {
        out.push(MergedPassThroughRun {
            lane,
            color,
            style,
            start_row,
            end_row,
        });
    }

    out.sort_by_key(|run| (run.lane, run.start_row, run.end_row));
}

#[must_use]
pub fn merge_passthrough_runs(rows: &[DagTableRow<'_>]) -> Vec<MergedPassThroughRun> {
    let mut scratch = DagPassthroughScratch::default();
    let mut completed = Vec::new();
    merge_passthrough_runs_into(rows, &mut scratch, &mut completed);
    completed
}

#[inline]
fn lane_center_x(lane_col_x: f32, lane_scroll_x: f32, pitch: f32, lane: LaneIndex) -> f32 {
    lane_col_x + DAG_LANE_COLUMN_PADDING_X + (f32::from(lane.raw()) + 0.5) * pitch - lane_scroll_x
}

#[expect(
    clippy::too_many_arguments,
    reason = "analytic curve emitter passes geometry endpoints, style and primitive buffers directly"
)]
fn emit_s_curve_segment(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    color: Token,
    style: EdgeStyle,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let mid = [(start[0] + end[0]) * 0.5, (start[1] + end[1]) * 0.5];
    let c1 = [start[0], mid[1]];
    let c2 = [end[0], mid[1]];

    match style {
        EdgeStyle::Solid => {
            quad_bezier_stroke(
                start, c1, mid, thickness, color, 1.0, z, primitives, payloads,
            );
            quad_bezier_stroke(mid, c2, end, thickness, color, 1.0, z, primitives, payloads);
        }
        EdgeStyle::Dashed => {
            let (a0, a1, a2) = sub_quad_bezier(start, c1, mid, 0.0, 0.72);
            quad_bezier_stroke(a0, a1, a2, thickness, color, 0.9, z, primitives, payloads);
            let (b0, b1, b2) = sub_quad_bezier(mid, c2, end, 0.28, 1.0);
            quad_bezier_stroke(b0, b1, b2, thickness, color, 0.9, z, primitives, payloads);
        }
    }
}

fn sub_quad_bezier(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    t0: f32,
    t1: f32,
) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let eval = |t: f32| -> [f32; 2] {
        let u = 1.0 - t;
        [
            u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
            u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
        ]
    };
    let deriv = |t: f32| -> [f32; 2] {
        [
            2.0 * (1.0 - t) * (p1[0] - p0[0]) + 2.0 * t * (p2[0] - p1[0]),
            2.0 * (1.0 - t) * (p1[1] - p0[1]) + 2.0 * t * (p2[1] - p1[1]),
        ]
    };
    let q0 = eval(t0);
    let q2 = eval(t1);
    let d0 = deriv(t0);
    let dt = (t1 - t0) * 0.5;
    let q1 = [q0[0] + d0[0] * dt, q0[1] + d0[1] * dt];
    (q0, q1, q2)
}

#[expect(
    clippy::too_many_arguments,
    reason = "node glyph emitter needs center, radius, stroke width, theme tokens and output buffers"
)]
fn emit_node_glyph(
    center: [f32; 2],
    radius: f32,
    stroke_width: f32,
    glyph: DagNodeGlyph,
    lane_token: Token,
    bg_token: Token,
    high_contrast: bool,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let eff_r = if high_contrast { radius + 0.5 } else { radius };
    match glyph {
        DagNodeGlyph::SolidDot => {
            let dot_rect = Rect::new(
                center[0] - eff_r,
                center[1] - eff_r,
                eff_r * 2.0,
                eff_r * 2.0,
            );
            primitives.push(circle(dot_rect, lane_token, z));
        }
        DagNodeGlyph::HollowRing => {
            let inner_rect = Rect::new(
                center[0] - eff_r,
                center[1] - eff_r,
                eff_r * 2.0,
                eff_r * 2.0,
            );
            primitives.push(circle(inner_rect, bg_token, z));
            arc_stroke(
                center,
                eff_r,
                0.0,
                TAU,
                stroke_width,
                lane_token,
                1.0,
                z + 1,
                primitives,
                payloads,
            );
        }
        DagNodeGlyph::DoubleRing => {
            let outer_r = eff_r + 1.5;
            let bg_rect = Rect::new(
                center[0] - outer_r,
                center[1] - outer_r,
                outer_r * 2.0,
                outer_r * 2.0,
            );
            primitives.push(circle(bg_rect, bg_token, z));
            arc_stroke(
                center,
                outer_r,
                0.0,
                TAU,
                (stroke_width * 0.85).max(1.5),
                lane_token,
                1.0,
                z + 1,
                primitives,
                payloads,
            );
            let inner_r = (eff_r * 0.55).max(1.5);
            let inner_rect = Rect::new(
                center[0] - inner_r,
                center[1] - inner_r,
                inner_r * 2.0,
                inner_r * 2.0,
            );
            primitives.push(circle(inner_rect, lane_token, z + 2));
        }
        DagNodeGlyph::Diamond => {
            let d = eff_r + 1.0;
            let pts = [
                [center[0], center[1] - d],
                [center[0] + d, center[1]],
                [center[0], center[1] + d],
                [center[0] - d, center[1]],
                [center[0], center[1] - d],
            ];
            let core_r = (eff_r * 0.55).max(1.5);
            let core_rect = Rect::new(
                center[0] - core_r,
                center[1] - core_r,
                core_r * 2.0,
                core_r * 2.0,
            );
            primitives.push(circle(core_rect, bg_token, z));
            polyline_stroke(
                &pts,
                stroke_width,
                lane_token,
                1.0,
                z + 1,
                primitives,
                payloads,
            );
        }
    }
}

#[inline]
fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let min_x = a.origin.x.max(b.origin.x);
    let min_y = a.origin.y.max(b.origin.y);
    let max_x = a.max().x.min(b.max().x);
    let max_y = a.max().y.min(b.max().y);
    if max_x <= min_x || max_y <= min_y {
        None
    } else {
        Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
    }
}

#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "DAG table emitter accepts descriptor, state, virtual metrics, visible rows, header glyphs and control state"
)]
pub fn emit_dag_table(
    node: u64,
    desc: &DagTableDesc,
    state: &DagTableState,
    total_rows: usize,
    max_lanes: u16,
    rows: &[DagTableRow<'_>],
    header_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let body = desc.body_rect();
    let header = desc.header_rect();
    let lane_col_w = state.lane_column_width(desc, max_lanes);
    let lane_body_rect = desc.lane_column_body_rect(lane_col_w);
    let stroke_w = desc.stroke_width();
    let pitch = desc.density.lane_pitch();
    let node_radius = desc.density.node_radius();

    let use_transparent = desc.transparent_background && !desc.high_contrast;
    if use_transparent {
        out.surfaces.push(
            SurfaceChrome::panel(desc.rect, desc.z)
                .with_node(node)
                .with_radius(0.0)
                .with_override(SurfaceOverride::Style(SurfaceStyle::Translucent)),
        );
    } else {
        out.surfaces.push(
            SurfaceChrome::panel(desc.rect, desc.z)
                .with_node(node)
                .with_radius(0.0)
                .with_override(SurfaceOverride::Style(SurfaceStyle::Solid)),
        );
        out.primitives
            .push(surface(desc.rect, 0.0, Token::SURFACE, desc.z));
    }

    let header_bg_token = if use_transparent {
        Token::CHROME_SURFACE
    } else {
        Token::HEADER_BG
    };
    out.primitives
        .push(surface(header, 0.0, header_bg_token, desc.z + 1));
    out.primitives.push(surface(
        Rect::new(header.origin.x, header.max().y - 1.0, header.size.x, 1.0),
        0.0,
        Token::DIVIDER,
        desc.z + 2,
    ));
    glyphs_with_opacity(
        header_glyphs,
        Token::TEXT_SECONDARY,
        1.0,
        desc.z + 3,
        &mut out.primitives,
        &mut out.payloads,
    );

    let lane_clip_idx = out.push_clip(GpuClipNode::from_aabb(lane_body_rect.to_min_max_array()));
    let body_clip_idx = out.push_clip(GpuClipNode::from_aabb(body.to_min_max_array()));

    let body_prim_start = out.primitives.len();
    for row in rows {
        let row_rect = desc.row_rect(row.index, state.scroll_y_f64());
        if row_rect.max().y <= body.origin.y || row_rect.origin.y >= body.max().y {
            continue;
        }
        let is_selected = state.is_selected(row.layout.id);
        let is_hovered = state.hovered() == Some(row.layout.id);

        if !use_transparent {
            let base_token = if row.index % 2 == 1 {
                Token::SURFACE_RAISED
            } else {
                Token::SURFACE
            };
            out.primitives
                .push(surface(row_rect, 0.0, base_token, desc.z + 2));
        }

        let (state_token, state_opacity) = if is_selected {
            (Token::PRIMARY_SOFT, 1.0)
        } else if is_hovered {
            (Token::HOVER, 1.0)
        } else {
            (Token::HOVER, 0.0)
        };
        let mut state_prim = surface(row_rect, 0.0, state_token, desc.z + 3);
        state_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z + 3, state_opacity);
        out.primitives.push(state_prim);

        let pill_h = 16.0_f32.min((row_rect.size.y - 6.0).max(2.0));
        let pill_y = row_rect.origin.y + (row_rect.size.y - pill_h) * 0.5;
        let mut indicator = surface(
            Rect::new(row_rect.origin.x + 2.0, pill_y, 3.0, pill_h),
            1.5,
            Token::PRIMARY,
            desc.z + 4,
        );
        indicator.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(desc.z + 4, if is_selected { 1.0 } else { 0.0 });
        out.primitives.push(indicator);

        out.primitives.push(surface(
            Rect::new(
                row_rect.origin.x,
                row_rect.max().y - 1.0,
                row_rect.size.x,
                1.0,
            ),
            0.0,
            Token::DIVIDER,
            desc.z + 4,
        ));

        glyphs_with_opacity(
            row.cell_glyphs,
            row.emphasis.text_token(),
            row.emphasis.text_opacity(),
            desc.z + 7,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    for prim in &mut out.primitives[body_prim_start..] {
        prim.clip_idx = body_clip_idx;
    }

    let lane_prim_start = out.primitives.len();

    let merged_runs = merge_passthrough_runs(rows);
    for run in merged_runs {
        let start_rect = desc.row_rect(run.start_row, state.scroll_y_f64());
        let end_rect = desc.row_rect(run.end_row, state.scroll_y_f64());
        let x = lane_center_x(
            lane_body_rect.origin.x,
            state.lane_scroll_x(),
            pitch,
            run.lane,
        );
        let y0 = start_rect.origin.y;
        let y1 = end_rect.max().y;
        let color = Token::dag_lane(run.color.as_usize());
        match run.style {
            EdgeStyle::Solid => {
                let mid = [x, (y0 + y1) * 0.5];
                quad_bezier_stroke(
                    [x, y0],
                    mid,
                    [x, y1],
                    stroke_w,
                    color,
                    1.0,
                    desc.z + 5,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            EdgeStyle::Dashed => {
                dashed_line_stroke(
                    [x, y0],
                    [x, y1],
                    stroke_w,
                    4.0,
                    3.0,
                    color,
                    0.95,
                    desc.z + 5,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
        }
    }

    for row in rows {
        let row_rect = desc.row_rect(row.index, state.scroll_y_f64());
        if row_rect.max().y <= body.origin.y || row_rect.origin.y >= body.max().y {
            continue;
        }
        let y_top = row_rect.origin.y;
        let y_mid = row_rect.origin.y + row_rect.size.y * 0.5;
        let y_bot = row_rect.max().y;

        for &seg in &row.layout.segments {
            match seg {
                DagEdgeSegment::PassThrough { .. } => {}
                DagEdgeSegment::IncomingTop { lane, color, style } => {
                    let x =
                        lane_center_x(lane_body_rect.origin.x, state.lane_scroll_x(), pitch, lane);
                    let token = Token::dag_lane(color.as_usize());
                    match style {
                        EdgeStyle::Solid => quad_bezier_stroke(
                            [x, y_top],
                            [x, (y_top + y_mid) * 0.5],
                            [x, y_mid],
                            stroke_w,
                            token,
                            1.0,
                            desc.z + 5,
                            &mut out.primitives,
                            &mut out.payloads,
                        ),
                        EdgeStyle::Dashed => dashed_line_stroke(
                            [x, y_top],
                            [x, y_mid],
                            stroke_w,
                            4.0,
                            3.0,
                            token,
                            0.95,
                            desc.z + 5,
                            &mut out.primitives,
                            &mut out.payloads,
                        ),
                    }
                }
                DagEdgeSegment::OutgoingBottom { lane, color, style } => {
                    let x =
                        lane_center_x(lane_body_rect.origin.x, state.lane_scroll_x(), pitch, lane);
                    let token = Token::dag_lane(color.as_usize());
                    match style {
                        EdgeStyle::Solid => quad_bezier_stroke(
                            [x, y_mid],
                            [x, (y_mid + y_bot) * 0.5],
                            [x, y_bot],
                            stroke_w,
                            token,
                            1.0,
                            desc.z + 5,
                            &mut out.primitives,
                            &mut out.payloads,
                        ),
                        EdgeStyle::Dashed => dashed_line_stroke(
                            [x, y_mid],
                            [x, y_bot],
                            stroke_w,
                            4.0,
                            3.0,
                            token,
                            0.95,
                            desc.z + 5,
                            &mut out.primitives,
                            &mut out.payloads,
                        ),
                    }
                }
                DagEdgeSegment::MergeIn {
                    from_lane,
                    to_lane,
                    color,
                    style,
                } => {
                    let x0 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        from_lane,
                    );
                    let x1 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        to_lane,
                    );
                    emit_s_curve_segment(
                        [x0, y_top],
                        [x1, y_mid],
                        stroke_w,
                        Token::dag_lane(color.as_usize()),
                        style,
                        desc.z + 6,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                DagEdgeSegment::ForkOut {
                    from_lane,
                    to_lane,
                    color,
                    style,
                } => {
                    let x0 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        from_lane,
                    );
                    let x1 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        to_lane,
                    );
                    emit_s_curve_segment(
                        [x0, y_mid],
                        [x1, y_bot],
                        stroke_w,
                        Token::dag_lane(color.as_usize()),
                        style,
                        desc.z + 6,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                DagEdgeSegment::LaneShift {
                    from_lane,
                    to_lane,
                    color,
                    style,
                } => {
                    let x0 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        from_lane,
                    );
                    let x1 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        to_lane,
                    );
                    emit_s_curve_segment(
                        [x0, y_top],
                        [x1, y_bot],
                        stroke_w,
                        Token::dag_lane(color.as_usize()),
                        style,
                        desc.z + 5,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                DagEdgeSegment::TruncatedJump {
                    lane, color, style, ..
                } => {
                    let x =
                        lane_center_x(lane_body_rect.origin.x, state.lane_scroll_x(), pitch, lane);
                    let token = Token::dag_lane(color.as_usize());
                    let _ = style;
                    dashed_line_stroke(
                        [x, y_top],
                        [x, y_bot],
                        stroke_w,
                        3.0,
                        3.0,
                        token,
                        0.85,
                        desc.z + 6,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
        }

        let node_x = lane_center_x(
            lane_body_rect.origin.x,
            state.lane_scroll_x(),
            pitch,
            row.layout.lane,
        );
        let bg_token = if row.index % 2 == 1 {
            Token::SURFACE_RAISED
        } else {
            Token::SURFACE
        };
        emit_node_glyph(
            [node_x, y_mid],
            node_radius,
            stroke_w,
            row.layout.glyph,
            Token::dag_lane(row.layout.color.as_usize()),
            bg_token,
            desc.high_contrast,
            desc.z + 7,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    for prim in &mut out.primitives[lane_prim_start..] {
        prim.clip_idx = lane_clip_idx;
    }

    let frozen_sep_x = desc.rect.origin.x + lane_col_w;
    if frozen_sep_x < desc.rect.max().x {
        out.primitives.push(surface(
            Rect::new(frozen_sep_x, desc.rect.origin.y, 1.0, desc.rect.size.y),
            0.0,
            Token::OUTLINE_STRONG,
            desc.z + 8,
        ));
    }

    let mut bar = state.scrollbar_desc(desc, total_rows);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let bar_out = emit_scrollbar(node, &bar);
    out.primitives.extend(bar_out.output.primitives);
    out.scroll_areas.push(ScrollableArea::from_scrollbar_desc(
        node,
        &bar,
        desc.scroll_persistence.clone(),
    ));

    let grid_label = if desc.label.trim().is_empty() {
        "DAG Table".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::Grid, grid_label, desc.rect)
        .clickable()
        .with_size_of_set(total_rows);
    a11y.disabled = control.disabled;

    out.hit = Some(
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_shape(Shape::Rect)
            .with_cursor(CursorKind::Default),
    );
    out.a11y = Some(a11y);
    out.focusable = !control.disabled;
    out.focus_visual = control
        .focus_visible
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 0.0));
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }

    if !control.disabled {
        let resize_rect = Rect::new(
            (frozen_sep_x - 4.0).max(desc.rect.origin.x),
            header.origin.y,
            8.0,
            header.size.y,
        );
        let resize_key = dag_lane_resize_node(node);
        let splitter_a11y = A11yNode::new(
            Role::Splitter,
            format!("Resize {}", desc.lane_column_title),
            resize_rect,
        )
        .with_focusable(true)
        .with_actions(A11yActions::from_iter([
            A11yAction::Focus,
            A11yAction::Increment,
            A11yAction::Decrement,
        ]));
        out.with_sub_control(
            resize_key,
            HitRegion::new(
                resize_key,
                CONTROL_LAYER,
                u32::from(desc.z) + 9,
                resize_rect,
            )
            .with_cursor(CursorKind::ResizeEastWest),
            splitter_a11y,
            false,
        );

        for row in rows {
            let row_rect = desc.row_rect(row.index, state.scroll_y_f64());
            let Some(clipped_row) = intersect_rect(row_rect, body) else {
                continue;
            };
            let r_key = dag_row_node(node, row.index);
            let mut row_a11y =
                A11yNode::new(Role::Row, format!("Row {}", row.index + 1), clipped_row)
                    .clickable()
                    .with_position_in_set(row.index + 1, total_rows.max(1));
            row_a11y.selected = state.is_selected(row.layout.id);
            out.with_sub_control(
                r_key,
                HitRegion::new(r_key, CONTROL_LAYER, u32::from(desc.z) + 5, clipped_row)
                    .with_cursor(CursorKind::Pointer),
                row_a11y,
                false,
            );
        }
    }

    out
}

impl crate::skeleton::SkeletonDerivable for DagTableDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let lane_width = if viewport.width.is_finite() && viewport.width > 0.0 {
            recommended_lane_column_width(2, self.density, viewport.width)
        } else {
            self.lane_column_min_width
        };
        let mut columns = Vec::with_capacity(self.data_columns.len() + 1);
        columns.push(crate::skeleton::SkeletonColumnSpec::badge(lane_width));
        for col in &self.data_columns {
            let hint = match col.align {
                crate::table::AlignX::End => crate::skeleton::ColumnSkeletonHint::TextRight,
                crate::table::AlignX::Start | crate::table::AlignX::Center => {
                    crate::skeleton::ColumnSkeletonHint::TextLeft
                }
            };
            columns.push(crate::skeleton::SkeletonColumnSpec::new(col.width, hint));
        }
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| self.density.row_height());
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height: self.header_height,
            row_height,
            leading_checkbox_width: 0.0,
            show_header: viewport.show_header.unwrap_or(true),
            gap: 0.0,
        }
    }
}
