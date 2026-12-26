#![forbid(unsafe_op_in_unsafe_fn)]

use rustc_hash::FxHashMap;
pub use taffy::AvailableSpace;
use taffy::prelude::*;
use taffy::{Layout, LayoutInput, LayoutOutput, TaffyTree};
use unbound_abi::{
    Align, Dim, DimUnit, Display, Edges, FlexDirection, Justify, NodeFlags, Position, RawNodeDesc,
};
use unbound_math::{Rect, Vec2};
use unbound_world::{NodeId, UiWorld};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutStats {
    pub nodes_visited: u32,
    pub boundaries_solved: u32,
    pub taffy_us: u64,
    pub sync_us: u64,
}

impl LayoutStats {
    #[must_use]
    pub fn total_us(&self) -> u64 {
        self.taffy_us.saturating_add(self.sync_us)
    }
}

const MAX_LAYOUT_COORD: f32 = 16_777_216.0;
const MAX_FLEX_FACTOR: f32 = 1_000_000.0;
const MAX_PERCENT_FRACTION: f32 = 10_000.0;
const MIN_ASPECT_RATIO: f32 = 1e-4;
const MAX_ASPECT_RATIO: f32 = 1e4;

#[inline]
fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_LAYOUT_COORD, MAX_LAYOUT_COORD)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, MAX_LAYOUT_COORD)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_viewport_axis(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(1.0, MAX_LAYOUT_COORD)
    } else {
        1.0
    }
}

#[inline]
fn sanitize_flex_factor(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, MAX_FLEX_FACTOR)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_percent_fraction(v: f32) -> f32 {
    if v.is_finite() {
        (v / 100.0).clamp(0.0, MAX_PERCENT_FRACTION)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_aspect_ratio(v: f32) -> Option<f32> {
    (v.is_finite() && v > 0.0).then(|| v.clamp(MIN_ASPECT_RATIO, MAX_ASPECT_RATIO))
}

#[inline]
fn dim_eq_bits(a: Dim, b: Dim) -> bool {
    a.unit == b.unit && a.value.to_bits() == b.value.to_bits()
}

#[inline]
fn edges_eq_bits(a: Edges, b: Edges) -> bool {
    a.left.to_bits() == b.left.to_bits()
        && a.top.to_bits() == b.top.to_bits()
        && a.right.to_bits() == b.right.to_bits()
        && a.bottom.to_bits() == b.bottom.to_bits()
}

#[inline]
fn opt_vec2_eq_bits(a: Option<Vec2>, b: Option<Vec2>) -> bool {
    match (a, b) {
        (Some(va), Some(vb)) => {
            va.x.to_bits() == vb.x.to_bits() && va.y.to_bits() == vb.y.to_bits()
        }
        (None, None) => true,
        _ => false,
    }
}

fn dim(d: Dim) -> Dimension {
    match d.kind() {
        DimUnit::Px => Dimension::length(sanitize_non_negative(d.value)),
        DimUnit::Percent => Dimension::percent(sanitize_percent_fraction(d.value)),
        DimUnit::Fr => Dimension::length(sanitize_non_negative(d.value)),
        DimUnit::Auto => Dimension::auto(),
    }
}

fn inset(d: Dim) -> LengthPercentageAuto {
    match d.kind() {
        DimUnit::Px => LengthPercentageAuto::length(sanitize_finite(d.value)),
        DimUnit::Percent => LengthPercentageAuto::percent(sanitize_percent_fraction(d.value)),
        _ => LengthPercentageAuto::auto(),
    }
}

fn size_bound(d: Dim) -> LengthPercentageAuto {
    match d.kind() {
        DimUnit::Px => LengthPercentageAuto::length(sanitize_non_negative(d.value)),
        DimUnit::Percent => LengthPercentageAuto::percent(sanitize_percent_fraction(d.value)),
        _ => LengthPercentageAuto::auto(),
    }
}

fn fixed(v: f32) -> LengthPercentage {
    LengthPercentage::length(sanitize_non_negative(v))
}

fn grid_track<S: taffy::style::CheapCloneStr>(d: Dim) -> taffy::style::GridTemplateComponent<S> {
    use taffy::style::{MaxTrackSizingFunction, MinTrackSizingFunction};
    use taffy::style_helpers;
    match d.kind() {
        DimUnit::Px => {
            let len = sanitize_non_negative(d.value);
            style_helpers::minmax(
                MinTrackSizingFunction::length(len),
                MaxTrackSizingFunction::length(len),
            )
        }
        DimUnit::Percent => {
            let percent = if d.value.is_finite() {
                (d.value / 100.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            style_helpers::minmax(
                MinTrackSizingFunction::percent(percent),
                MaxTrackSizingFunction::percent(percent),
            )
        }
        DimUnit::Fr => style_helpers::flex(sanitize_flex_factor(d.value)),
        DimUnit::Auto => style_helpers::minmax(
            MinTrackSizingFunction::auto(),
            MaxTrackSizingFunction::auto(),
        ),
    }
}

fn grid_placement(start: i16, span_count: u8) -> taffy::Line<taffy::style::GridPlacement> {
    use taffy::style::GridPlacement;
    use taffy::style_helpers::{line, span};
    if span_count > 0 {
        if start > 0 {
            taffy::Line {
                start: line(start),
                end: line(start.saturating_add(i16::from(span_count))),
            }
        } else {
            taffy::Line {
                start: GridPlacement::Auto,
                end: span(u16::from(span_count)),
            }
        }
    } else if start > 0 {
        taffy::Line {
            start: line(start),
            end: GridPlacement::Auto,
        }
    } else {
        taffy::Line::default()
    }
}

fn align_items(a: Align) -> taffy::AlignItems {
    match a {
        Align::FlexStart => taffy::AlignItems::FLEX_START,
        Align::Baseline => taffy::AlignItems::BASELINE,
        Align::FlexEnd => taffy::AlignItems::FLEX_END,
        Align::Center => taffy::AlignItems::CENTER,
        Align::Stretch => taffy::AlignItems::STRETCH,
    }
}

fn align_self(a: Align) -> Option<taffy::AlignSelf> {
    match a {
        Align::FlexStart => Some(taffy::AlignSelf::FLEX_START),
        Align::Baseline => Some(taffy::AlignSelf::BASELINE),
        Align::FlexEnd => Some(taffy::AlignSelf::FLEX_END),
        Align::Center => Some(taffy::AlignSelf::CENTER),
        Align::Stretch => None,
    }
}

fn justify(j: Justify) -> taffy::JustifyContent {
    match j {
        Justify::FlexStart => taffy::JustifyContent::START,
        Justify::FlexEnd => taffy::JustifyContent::END,
        Justify::Center => taffy::JustifyContent::CENTER,
        Justify::SpaceBetween => taffy::JustifyContent::SPACE_BETWEEN,
        Justify::SpaceAround => taffy::JustifyContent::SPACE_AROUND,
        Justify::SpaceEvenly => taffy::JustifyContent::SPACE_EVENLY,
    }
}

fn display(d: Display) -> taffy::Display {
    match d {
        Display::Flex => taffy::Display::Flex,
        Display::Grid => taffy::Display::Grid,
        Display::Block => taffy::Display::Block,
        Display::None => taffy::Display::None,
    }
}

fn direction(d: FlexDirection) -> taffy::FlexDirection {
    match d {
        FlexDirection::Row => taffy::FlexDirection::Row,
        FlexDirection::Column => taffy::FlexDirection::Column,
        FlexDirection::RowReverse => taffy::FlexDirection::RowReverse,
        FlexDirection::ColumnReverse => taffy::FlexDirection::ColumnReverse,
    }
}

#[must_use]
pub fn style_for(world: &UiWorld, id: NodeId) -> Style {
    let Some(node) = world.get(id) else {
        return Style::default();
    };
    style_for_desc(&node.desc)
}

fn style_for_desc(d: &RawNodeDesc) -> Style {
    let clips_x = d.is_clipping() || d.has(NodeFlags::SCROLL_X);
    let clips_y = d.is_clipping() || d.has(NodeFlags::SCROLL_Y);
    let mut style = Style {
        display: display(d.display_kind()),
        flex_direction: direction(d.direction_kind()),
        align_items: align_items(d.align_items_kind()),
        align_self: align_self(d.align_self_kind()),
        justify_content: justify(d.justify_kind()),
        flex_wrap: if d.has(NodeFlags::WRAP) {
            taffy::FlexWrap::Wrap
        } else {
            taffy::FlexWrap::NoWrap
        },
        size: taffy::Size {
            width: dim(d.width),
            height: dim(d.height),
        },
        min_size: taffy::Size {
            width: size_bound(d.min_width),
            height: size_bound(d.min_height),
        },
        max_size: taffy::Size {
            width: size_bound(d.max_width),
            height: size_bound(d.max_height),
        },
        padding: taffy::Rect {
            left: fixed(d.padding.left),
            top: fixed(d.padding.top),
            right: fixed(d.padding.right),
            bottom: fixed(d.padding.bottom),
        },
        margin: taffy::Rect {
            left: inset(Dim::px(d.margin.left)),
            top: inset(Dim::px(d.margin.top)),
            right: inset(Dim::px(d.margin.right)),
            bottom: inset(Dim::px(d.margin.bottom)),
        },
        border: taffy::Rect {
            left: fixed(d.border_width),
            top: fixed(d.border_width),
            right: fixed(d.border_width),
            bottom: fixed(d.border_width),
        },
        gap: taffy::Size {
            width: fixed(d.gap_column),
            height: fixed(d.gap_row),
        },
        flex_grow: sanitize_flex_factor(d.flex_grow),
        flex_shrink: sanitize_flex_factor(d.flex_shrink),
        flex_basis: dim(d.flex_basis),
        position: match d.position_kind() {
            Position::Relative => taffy::Position::Relative,
            Position::Absolute => taffy::Position::Absolute,
        },
        inset: taffy::Rect {
            left: inset(Dim::px(d.inset.left)),
            top: inset(Dim::px(d.inset.top)),
            right: if d.position_kind() == Position::Absolute
                && d.width.kind() == DimUnit::Auto
                && d.inset.right == 0.0
            {
                LengthPercentageAuto::auto()
            } else {
                inset(Dim::px(d.inset.right))
            },
            bottom: if d.position_kind() == Position::Absolute
                && d.height.kind() == DimUnit::Auto
                && d.inset.bottom == 0.0
            {
                LengthPercentageAuto::auto()
            } else {
                inset(Dim::px(d.inset.bottom))
            },
        },
        overflow: taffy::Point {
            x: if clips_x {
                taffy::Overflow::Hidden
            } else {
                taffy::Overflow::Visible
            },
            y: if clips_y {
                taffy::Overflow::Hidden
            } else {
                taffy::Overflow::Visible
            },
        },
        ..Default::default()
    };
    if let Some(ratio) = sanitize_aspect_ratio(d.aspect_ratio) {
        style.aspect_ratio = Some(ratio);
    }
    let width_fr = d.width.kind() == DimUnit::Fr;
    let height_fr = d.height.kind() == DimUnit::Fr;
    if width_fr || height_fr {
        style.flex_grow = match (width_fr, height_fr) {
            (true, true) => {
                sanitize_flex_factor(d.width.value).max(sanitize_flex_factor(d.height.value))
            }
            (true, false) => sanitize_flex_factor(d.width.value),
            (false, true) => sanitize_flex_factor(d.height.value),
            (false, false) => 0.0,
        };
        style.flex_basis = Dimension::length(0.0);
        if width_fr {
            style.size.width = Dimension::auto();
        }
        if height_fr {
            style.size.height = Dimension::auto();
        }
    }
    if d.display_kind() == Display::Grid {
        let columns = usize::from(d.grid_col_count).min(d.grid_cols.len());
        let rows = usize::from(d.grid_row_count).min(d.grid_rows.len());
        style.grid_template_columns = d.grid_cols[..columns]
            .iter()
            .copied()
            .map(grid_track)
            .collect();
        style.grid_template_rows = d.grid_rows[..rows]
            .iter()
            .copied()
            .map(grid_track)
            .collect();
    }
    style.grid_column = grid_placement(d.grid_col_start, d.grid_col_span);
    style.grid_row = grid_placement(d.grid_row_start, d.grid_row_span);
    style
}

fn measure_leaf(
    input: LayoutInput,
    style: &Style,
    id: Option<NodeId>,
    world: &UiWorld,
) -> LayoutOutput {
    let intrinsic = id
        .and_then(|id| world.get(id))
        .and_then(|n| n.measure)
        .unwrap_or(Vec2::ZERO);
    let intrinsic_w = sanitize_non_negative(intrinsic.x);
    let intrinsic_h = sanitize_non_negative(intrinsic.y);
    taffy::compute_leaf_layout(
        input,
        style,
        |_, _| 0.0,
        |known, _| taffy::Size {
            width: sanitize_non_negative(known.width.unwrap_or(intrinsic_w)),
            height: sanitize_non_negative(known.height.unwrap_or(intrinsic_h)),
        },
    )
}

fn available(viewport: Vec2) -> taffy::Size<AvailableSpace> {
    taffy::Size {
        width: AvailableSpace::Definite(sanitize_viewport_axis(viewport.x)),
        height: AvailableSpace::Definite(sanitize_viewport_axis(viewport.y)),
    }
}

fn definite_size(world: &UiWorld, id: NodeId) -> (Option<f32>, Option<f32>) {
    let Some(node) = world.get(id) else {
        return (None, None);
    };
    let px = |d: Dim| {
        if d.unit == DimUnit::Px as u8 && d.value.is_finite() {
            Some(sanitize_non_negative(d.value))
        } else {
            None
        }
    };
    (px(node.desc.width), px(node.desc.height))
}

fn rect_of(layout: &Layout) -> Rect {
    Rect::new(
        sanitize_finite(layout.location.x),
        sanitize_finite(layout.location.y),
        sanitize_non_negative(layout.size.width),
        sanitize_non_negative(layout.size.height),
    )
}

fn preorder_into(world: &UiWorld, root: NodeId, out: &mut Vec<NodeId>, stack: &mut Vec<NodeId>) {
    out.clear();
    stack.clear();
    if world.get(root).is_none() {
        return;
    }
    stack.push(root);
    while let Some(id) = stack.pop() {
        out.push(id);
        let start = stack.len();
        let mut child = world.get(id).map(|n| n.first_child);
        while let Some(c) = child {
            if c.is_none() {
                break;
            }
            stack.push(c);
            child = world.get(c).map(|n| n.next_sibling);
        }
        stack[start..].reverse();
    }
}

fn hash_text(text: Option<&str>) -> u64 {
    let Some(s) = text else {
        return 0;
    };
    use core::hash::{Hash, Hasher};
    let mut hasher = rustc_hash::FxHasher::default();
    s.hash(&mut hasher);
    hasher.finish()
}

const LAYOUT_STYLE_FLAGS_MASK: u32 = NodeFlags::CLIP.bits()
    | NodeFlags::SCROLL_X.bits()
    | NodeFlags::SCROLL_Y.bits()
    | NodeFlags::WRAP.bits();

struct GridTracksKey {
    cols: [Dim; 8],
    rows: [Dim; 8],
    col_count: u8,
    row_count: u8,
}

struct LayoutStyleKey {
    width: Dim,
    height: Dim,
    min_width: Dim,
    min_height: Dim,
    max_width: Dim,
    max_height: Dim,
    padding: Edges,
    margin: Edges,
    inset: Edges,
    gap_row: f32,
    gap_column: f32,
    flex_grow: f32,
    flex_shrink: f32,
    flex_basis: Dim,
    aspect_ratio: f32,
    border_width: f32,
    display: u8,
    direction: u8,
    align_items: u8,
    align_self: u8,
    justify: u8,
    position: u8,
    layout_flags: u32,
    grid_col_start: i16,
    grid_row_start: i16,
    grid_col_span: u8,
    grid_row_span: u8,
    grid_tracks: Option<Box<GridTracksKey>>,
}

impl LayoutStyleKey {
    fn from_desc(d: &RawNodeDesc) -> Self {
        let grid_tracks = if d.display_kind() == Display::Grid {
            Some(Box::new(GridTracksKey {
                cols: d.grid_cols,
                rows: d.grid_rows,
                col_count: d.grid_col_count,
                row_count: d.grid_row_count,
            }))
        } else {
            None
        };
        Self {
            width: d.width,
            height: d.height,
            min_width: d.min_width,
            min_height: d.min_height,
            max_width: d.max_width,
            max_height: d.max_height,
            padding: d.padding,
            margin: d.margin,
            inset: d.inset,
            gap_row: d.gap_row,
            gap_column: d.gap_column,
            flex_grow: d.flex_grow,
            flex_shrink: d.flex_shrink,
            flex_basis: d.flex_basis,
            aspect_ratio: d.aspect_ratio,
            border_width: d.border_width,
            display: d.display,
            direction: d.direction,
            align_items: d.align_items,
            align_self: d.align_self,
            justify: d.justify,
            position: d.position,
            layout_flags: d.flags & LAYOUT_STYLE_FLAGS_MASK,
            grid_col_start: d.grid_col_start,
            grid_row_start: d.grid_row_start,
            grid_col_span: d.grid_col_span,
            grid_row_span: d.grid_row_span,
            grid_tracks,
        }
    }

    fn matches_desc(&self, d: &RawNodeDesc) -> bool {
        if !dim_eq_bits(self.width, d.width)
            || !dim_eq_bits(self.height, d.height)
            || !dim_eq_bits(self.min_width, d.min_width)
            || !dim_eq_bits(self.min_height, d.min_height)
            || !dim_eq_bits(self.max_width, d.max_width)
            || !dim_eq_bits(self.max_height, d.max_height)
            || !edges_eq_bits(self.padding, d.padding)
            || !edges_eq_bits(self.margin, d.margin)
            || !edges_eq_bits(self.inset, d.inset)
            || self.gap_row.to_bits() != d.gap_row.to_bits()
            || self.gap_column.to_bits() != d.gap_column.to_bits()
            || self.flex_grow.to_bits() != d.flex_grow.to_bits()
            || self.flex_shrink.to_bits() != d.flex_shrink.to_bits()
            || !dim_eq_bits(self.flex_basis, d.flex_basis)
            || self.aspect_ratio.to_bits() != d.aspect_ratio.to_bits()
            || self.border_width.to_bits() != d.border_width.to_bits()
            || self.display != d.display
            || self.direction != d.direction
            || self.align_items != d.align_items
            || self.align_self != d.align_self
            || self.justify != d.justify
            || self.position != d.position
            || self.layout_flags != (d.flags & LAYOUT_STYLE_FLAGS_MASK)
            || self.grid_col_start != d.grid_col_start
            || self.grid_row_start != d.grid_row_start
            || self.grid_col_span != d.grid_col_span
            || self.grid_row_span != d.grid_row_span
        {
            return false;
        }
        if d.display_kind() == Display::Grid {
            let Some(tracks) = self.grid_tracks.as_deref() else {
                return false;
            };
            let cols = usize::from(d.grid_col_count).min(d.grid_cols.len());
            let rows = usize::from(d.grid_row_count).min(d.grid_rows.len());
            tracks.col_count == d.grid_col_count
                && tracks.row_count == d.grid_row_count
                && tracks.cols[..cols]
                    .iter()
                    .zip(&d.grid_cols[..cols])
                    .all(|(&a, &b)| dim_eq_bits(a, b))
                && tracks.rows[..rows]
                    .iter()
                    .zip(&d.grid_rows[..rows])
                    .all(|(&a, &b)| dim_eq_bits(a, b))
        } else {
            self.grid_tracks.is_none()
        }
    }

    #[inline]
    fn is_absolute(&self) -> bool {
        Position::from_u8(self.position) == Position::Absolute
    }
}

struct NodeSyncCache {
    layout_key: LayoutStyleKey,
    measure: Option<Vec2>,
    text_hash: u64,
    measure_fingerprint: u64,
    children: Vec<taffy::NodeId>,
}

fn new_taffy_tree() -> TaffyTree<NodeId> {
    let mut tree = TaffyTree::new();
    tree.disable_rounding();
    tree
}

pub struct LayoutEngine {
    taffy: TaffyTree<NodeId>,
    map: FxHashMap<NodeId, taffy::NodeId>,
    cache: FxHashMap<NodeId, NodeSyncCache>,
    rects: FxHashMap<NodeId, Rect>,
    changed: Vec<NodeId>,
    scratch_order: Vec<NodeId>,
    scratch_stack: Vec<NodeId>,
    scratch_children: Vec<taffy::NodeId>,
    scratch_dead: Vec<NodeId>,
    scratch_measured: Vec<(NodeId, Vec2)>,
    isolated_scratch: IsolatedSolverScratch,
}

impl Default for LayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for LayoutEngine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LayoutEngine")
            .field("nodes", &self.map.len())
            .finish_non_exhaustive()
    }
}

impl LayoutEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            taffy: new_taffy_tree(),
            map: FxHashMap::default(),
            cache: FxHashMap::default(),
            rects: FxHashMap::default(),
            changed: Vec::new(),
            scratch_order: Vec::new(),
            scratch_stack: Vec::new(),
            scratch_children: Vec::new(),
            scratch_dead: Vec::new(),
            scratch_measured: Vec::new(),
            isolated_scratch: IsolatedSolverScratch::new(),
        }
    }

    pub fn clear(&mut self) {
        self.taffy = new_taffy_tree();
        self.map.clear();
        self.cache.clear();
        self.rects.clear();
        self.changed.clear();
        self.scratch_order.clear();
        self.scratch_stack.clear();
        self.scratch_children.clear();
        self.scratch_dead.clear();
        self.scratch_measured.clear();
        self.isolated_scratch.clear();
    }

    #[must_use]
    pub fn node_count(&self) -> usize {
        self.map.len()
    }

    fn rebuild_tree(&mut self, world: &UiWorld, root: NodeId) {
        preorder_into(
            world,
            root,
            &mut self.scratch_order,
            &mut self.scratch_stack,
        );
        self.taffy = new_taffy_tree();
        self.map.clear();
        self.cache.clear();
        self.rects.clear();
        for &id in &self.scratch_order {
            let Some(node) = world.get(id) else {
                continue;
            };
            let style = style_for_desc(&node.desc);
            let measure = node.measure;
            let text_hash = hash_text(world.text(id));
            let measure_fingerprint = node.measure_fingerprint;
            if let Ok(t) = self.taffy.new_leaf_with_context(style, id) {
                self.map.insert(id, t);
                self.cache.insert(
                    id,
                    NodeSyncCache {
                        layout_key: LayoutStyleKey::from_desc(&node.desc),
                        measure,
                        text_hash,
                        measure_fingerprint,
                        children: Vec::new(),
                    },
                );
            }
        }
        for &id in &self.scratch_order {
            let Some(t) = self.map.get(&id).copied() else {
                continue;
            };
            self.scratch_children.clear();
            self.scratch_children
                .extend(world.children(id).filter_map(|c| self.map.get(&c).copied()));
            if !self.scratch_children.is_empty() {
                let _ = self.taffy.set_children(t, &self.scratch_children);
                if let Some(cached) = self.cache.get_mut(&id) {
                    cached.children.clear();
                    cached.children.extend_from_slice(&self.scratch_children);
                }
            }
        }
    }

    pub fn sync(&mut self, world: &UiWorld, root: NodeId) {
        let is_full_tree = root == world.root();
        if is_full_tree {
            self.scratch_dead.clear();
            self.scratch_dead
                .extend(self.map.keys().copied().filter(|id| !world.contains(*id)));
            let dead_has_absolute = self.scratch_dead.iter().any(|id| {
                self.cache
                    .get(id)
                    .is_some_and(|c| c.layout_key.is_absolute())
            });
            if dead_has_absolute {
                self.rebuild_tree(world, world.root());
                return;
            }
            for &id in &self.scratch_dead {
                if let Some(taffy_id) = self.map.remove(&id) {
                    let _ = self.taffy.remove(taffy_id);
                }
                self.cache.remove(&id);
                self.rects.remove(&id);
            }
        }

        preorder_into(
            world,
            root,
            &mut self.scratch_order,
            &mut self.scratch_stack,
        );
        for &id in &self.scratch_order {
            let Some(node) = world.get(id) else {
                continue;
            };
            let measure = node.measure;
            let text_hash = hash_text(world.text(id));
            let measure_fingerprint = node.measure_fingerprint;
            match self.map.get(&id).copied() {
                Some(t) => {
                    if let Some(cached) = self.cache.get_mut(&id) {
                        if !cached.layout_key.matches_desc(&node.desc) {
                            let style = style_for_desc(&node.desc);
                            let _ = self.taffy.set_style(t, style);
                            cached.layout_key = LayoutStyleKey::from_desc(&node.desc);
                            cached.measure = measure;
                            cached.text_hash = text_hash;
                            cached.measure_fingerprint = measure_fingerprint;
                        } else if !opt_vec2_eq_bits(cached.measure, measure)
                            || cached.text_hash != text_hash
                            || cached.measure_fingerprint != measure_fingerprint
                        {
                            let _ = self.taffy.mark_dirty(t);
                            cached.measure = measure;
                            cached.text_hash = text_hash;
                            cached.measure_fingerprint = measure_fingerprint;
                        }
                    } else {
                        let style = style_for_desc(&node.desc);
                        let _ = self.taffy.set_style(t, style);
                        self.cache.insert(
                            id,
                            NodeSyncCache {
                                layout_key: LayoutStyleKey::from_desc(&node.desc),
                                measure,
                                text_hash,
                                measure_fingerprint,
                                children: Vec::new(),
                            },
                        );
                    }
                }
                None => {
                    let style = style_for_desc(&node.desc);
                    if let Ok(t) = self.taffy.new_leaf_with_context(style, id) {
                        self.map.insert(id, t);
                        self.cache.insert(
                            id,
                            NodeSyncCache {
                                layout_key: LayoutStyleKey::from_desc(&node.desc),
                                measure,
                                text_hash,
                                measure_fingerprint,
                                children: Vec::new(),
                            },
                        );
                    }
                }
            }
        }

        for &id in &self.scratch_order {
            let Some(t) = self.map.get(&id).copied() else {
                continue;
            };
            self.scratch_children.clear();
            self.scratch_children.extend(
                world
                    .children(id)
                    .filter(|c| is_full_tree || world.contains(*c))
                    .filter_map(|c| self.map.get(&c).copied()),
            );
            let unchanged = self
                .cache
                .get(&id)
                .is_some_and(|cached| cached.children == self.scratch_children);
            if !unchanged {
                let _ = self.taffy.set_children(t, &self.scratch_children);
                if let Some(cached) = self.cache.get_mut(&id) {
                    cached.children.clear();
                    cached.children.extend_from_slice(&self.scratch_children);
                }
            }
        }
    }

    pub fn solve(&mut self, world: &mut UiWorld, root: NodeId, viewport: Vec2) -> LayoutStats {
        let sync_start = std::time::Instant::now();
        self.sync(world, root);
        let sync_us = sync_start.elapsed().as_micros() as u64;

        let Some(taffy_root) = self.map.get(&root).copied() else {
            return LayoutStats {
                sync_us,
                ..Default::default()
            };
        };

        let start = std::time::Instant::now();
        {
            let world_ref: &UiWorld = world;
            let taffy = &mut self.taffy;
            let _ = taffy.compute_layout_with_measure(
                taffy_root,
                available(viewport),
                |input: LayoutInput,
                 _node: taffy::NodeId,
                 ctx: Option<&mut NodeId>,
                 style: &Style| {
                    measure_leaf(input, style, ctx.map(|c| *c), world_ref)
                },
            );
        }
        let taffy_us = start.elapsed().as_micros() as u64;

        let visited = self.collect(world, root);
        world.apply_rects(&self.rects);
        LayoutStats {
            nodes_visited: visited,
            boundaries_solved: 1,
            taffy_us,
            sync_us,
        }
    }

    pub fn solve_with_measurer<F>(
        &mut self,
        world: &mut UiWorld,
        root: NodeId,
        viewport: Vec2,
        mut measure_fn: F,
    ) -> LayoutStats
    where
        F: FnMut(NodeId, Option<f32>, taffy::Size<AvailableSpace>) -> Vec2,
    {
        let sync_start = std::time::Instant::now();
        self.sync(world, root);
        let sync_us = sync_start.elapsed().as_micros() as u64;

        let Some(taffy_root) = self.map.get(&root).copied() else {
            return LayoutStats {
                sync_us,
                ..Default::default()
            };
        };

        let start = std::time::Instant::now();
        self.scratch_measured.clear();
        {
            let world_ref: &UiWorld = world;
            let taffy = &mut self.taffy;
            let measured = &mut self.scratch_measured;
            let _ = taffy.compute_layout_with_measure(
                taffy_root,
                available(viewport),
                |input: LayoutInput,
                 _node: taffy::NodeId,
                 ctx: Option<&mut NodeId>,
                 style: &Style| {
                    measure_wrapped_leaf(
                        input,
                        style,
                        ctx.map(|c| *c),
                        world_ref,
                        &mut measure_fn,
                        measured,
                    )
                },
            );
        }
        for &(id, size) in &self.scratch_measured {
            if let Some(node) = world.get_mut(id) {
                node.measure = Some(size);
            }
            if let Some(cached) = self.cache.get_mut(&id) {
                cached.measure = Some(size);
            }
        }
        let taffy_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);

        let visited = self.collect(world, root);
        world.apply_rects(&self.rects);
        LayoutStats {
            nodes_visited: visited,
            boundaries_solved: 1,
            taffy_us,
            sync_us,
        }
    }

    fn previous_boundary_size(&self, world: &UiWorld, boundary: NodeId) -> Vec2 {
        self.rects.get(&boundary).map_or_else(
            || world.get(boundary).map_or(Vec2::ZERO, |n| n.rect.size),
            |r| r.size,
        )
    }

    fn commit_isolated_scratch(
        &mut self,
        world: &mut UiWorld,
        boundary: NodeId,
        fixed_w: Option<f32>,
        fixed_h: Option<f32>,
    ) -> u32 {
        commit_boundary_chunk(
            world,
            &mut self.rects,
            &mut self.cache,
            &mut self.changed,
            BoundaryTarget {
                id: boundary,
                fixed_w,
                fixed_h,
            },
            &self.isolated_scratch.out,
            &self.isolated_scratch.measured,
        )
    }

    pub fn solve_boundaries(
        &mut self,
        world: &mut UiWorld,
        boundaries: &[NodeId],
        viewport: Vec2,
    ) -> LayoutStats {
        if boundaries.is_empty() {
            return LayoutStats::default();
        }
        if boundaries.len() == 1 {
            return self.solve_subtree(world, boundaries[0], viewport);
        }

        for &b in boundaries {
            self.sync(world, b);
        }

        if let Some(pool) = layout_thread_pool() {
            use rayon::prelude::*;
            let start = std::time::Instant::now();
            let nested: Vec<Vec<(NodeId, Rect)>> = pool.install(|| {
                boundaries
                    .par_iter()
                    .map(|b| {
                        let prev_size = world.get(*b).map_or(Vec2::ZERO, |n| n.rect.size);
                        let (space, _, _) = resolve_boundary_space(world, *b, prev_size, viewport);
                        solve_isolated(world, *b, space)
                    })
                    .collect()
            });
            let taffy_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);

            let mut visited = 0u32;
            for (chunk, boundary) in nested.into_iter().zip(boundaries.iter().copied()) {
                let (fixed_w, fixed_h) = definite_size(world, boundary);
                visited = visited.saturating_add(commit_boundary_chunk(
                    world,
                    &mut self.rects,
                    &mut self.cache,
                    &mut self.changed,
                    BoundaryTarget {
                        id: boundary,
                        fixed_w,
                        fixed_h,
                    },
                    &chunk,
                    &[],
                ));
            }
            return LayoutStats {
                nodes_visited: visited,
                boundaries_solved: u32::try_from(boundaries.len()).unwrap_or(u32::MAX),
                taffy_us,
                sync_us: 0,
            };
        }

        let mut taffy_elapsed = std::time::Duration::ZERO;
        let mut visited = 0u32;
        for &boundary in boundaries {
            let prev_size = self.previous_boundary_size(world, boundary);
            let (space, fixed_w, fixed_h) =
                resolve_boundary_space(world, boundary, prev_size, viewport);
            let start = std::time::Instant::now();
            self.isolated_scratch.solve_in_place(world, boundary, space);
            taffy_elapsed += start.elapsed();
            visited += self.commit_isolated_scratch(world, boundary, fixed_w, fixed_h);
        }
        LayoutStats {
            nodes_visited: visited,
            boundaries_solved: boundaries.len() as u32,
            taffy_us: taffy_elapsed.as_micros() as u64,
            sync_us: 0,
        }
    }

    pub fn solve_boundaries_with_measurer<F>(
        &mut self,
        world: &mut UiWorld,
        boundaries: &[NodeId],
        viewport: Vec2,
        mut measure_fn: F,
    ) -> LayoutStats
    where
        F: FnMut(NodeId, Option<f32>, taffy::Size<AvailableSpace>) -> Vec2,
    {
        if boundaries.is_empty() {
            return LayoutStats::default();
        }
        if boundaries.len() == 1 {
            let boundary = boundaries[0];
            let prev_size = self.previous_boundary_size(world, boundary);
            let available_space = Vec2::new(
                if prev_size.x.is_finite() && prev_size.x > 0.0 {
                    prev_size.x
                } else {
                    viewport.x
                },
                if prev_size.y.is_finite() && prev_size.y > 0.0 {
                    prev_size.y
                } else {
                    viewport.y
                },
            );
            return self.solve_subtree_with_measurer_and_available_space(
                world,
                boundary,
                viewport,
                available_space,
                measure_fn,
            );
        }

        let sync_start = std::time::Instant::now();
        for &b in boundaries {
            self.sync(world, b);
        }
        let sync_us = sync_start.elapsed().as_micros() as u64;

        let mut taffy_elapsed = std::time::Duration::ZERO;
        let mut visited = 0u32;
        for &boundary in boundaries {
            let prev_size = self.previous_boundary_size(world, boundary);
            let (space, fixed_w, fixed_h) =
                resolve_boundary_space(world, boundary, prev_size, viewport);
            let start = std::time::Instant::now();
            self.isolated_scratch.solve_with_measurer_in_place(
                world,
                boundary,
                space,
                &mut measure_fn,
            );
            taffy_elapsed += start.elapsed();
            visited += self.commit_isolated_scratch(world, boundary, fixed_w, fixed_h);
        }
        LayoutStats {
            nodes_visited: visited,
            boundaries_solved: boundaries.len() as u32,
            taffy_us: taffy_elapsed.as_micros() as u64,
            sync_us,
        }
    }

    pub fn solve_subtree_with_measurer_and_available_space<F>(
        &mut self,
        world: &mut UiWorld,
        boundary: NodeId,
        viewport: Vec2,
        available_space: Vec2,
        mut measure_fn: F,
    ) -> LayoutStats
    where
        F: FnMut(NodeId, Option<f32>, taffy::Size<AvailableSpace>) -> Vec2,
    {
        let root = world.root();
        if boundary == root || !self.map.contains_key(&boundary) {
            return self.solve_with_measurer(world, root, viewport, measure_fn);
        }
        let sync_start = std::time::Instant::now();
        self.sync(world, boundary);
        let sync_us = sync_start.elapsed().as_micros() as u64;

        let (space, fixed_w, fixed_h) =
            resolve_boundary_space(world, boundary, available_space, viewport);
        let start = std::time::Instant::now();
        self.isolated_scratch
            .solve_with_measurer_in_place(world, boundary, space, &mut measure_fn);
        let taffy_us = start.elapsed().as_micros() as u64;

        let visited = self.commit_isolated_scratch(world, boundary, fixed_w, fixed_h);
        LayoutStats {
            nodes_visited: visited,
            boundaries_solved: 1,
            taffy_us,
            sync_us,
        }
    }

    pub fn solve_subtree(
        &mut self,
        world: &mut UiWorld,
        boundary: NodeId,
        viewport: Vec2,
    ) -> LayoutStats {
        let root = world.root();
        if boundary == root || !self.map.contains_key(&boundary) {
            return self.solve(world, root, viewport);
        }
        let sync_start = std::time::Instant::now();
        self.sync(world, boundary);
        let sync_us = sync_start.elapsed().as_micros() as u64;

        let prev_size = self.previous_boundary_size(world, boundary);
        let (space, fixed_w, fixed_h) =
            resolve_boundary_space(world, boundary, prev_size, viewport);
        let start = std::time::Instant::now();
        self.isolated_scratch.solve_in_place(world, boundary, space);
        let taffy_us = start.elapsed().as_micros() as u64;

        let visited = self.commit_isolated_scratch(world, boundary, fixed_w, fixed_h);
        LayoutStats {
            nodes_visited: visited,
            boundaries_solved: 1,
            taffy_us,
            sync_us,
        }
    }

    fn collect(&mut self, world: &UiWorld, root: NodeId) -> u32 {
        self.changed.clear();
        preorder_into(
            world,
            root,
            &mut self.scratch_order,
            &mut self.scratch_stack,
        );
        let mut visited = 0u32;
        for &id in &self.scratch_order {
            if let Some(t) = self.map.get(&id) {
                if let Ok(layout) = self.taffy.layout(*t) {
                    self.rects.insert(id, rect_of(layout));
                    self.changed.push(id);
                    visited += 1;
                }
            }
        }
        visited
    }

    #[must_use]
    pub fn rect(&self, id: NodeId) -> Option<Rect> {
        self.rects.get(&id).copied()
    }

    #[must_use]
    pub fn world_rect(&self, world: &UiWorld, id: NodeId) -> Option<Rect> {
        world.get(id).map(|node| node.world_rect)
    }
}

fn layout_worker_thread_count_for_cores(cores: usize) -> usize {
    (cores / 4).clamp(1, 4)
}

fn detected_layout_worker_thread_count() -> usize {
    let cores = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(4);
    layout_worker_thread_count_for_cores(cores)
}

fn layout_thread_pool() -> Option<&'static rayon::ThreadPool> {
    let num_threads = detected_layout_worker_thread_count();
    if num_threads <= 1 {
        return None;
    }
    static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(num_threads)
            .thread_name(|idx| format!("unbound-layout-{idx}"))
            .build()
            .ok()
    })
    .as_ref()
}

fn resolve_boundary_space(
    world: &UiWorld,
    boundary: NodeId,
    fallback: Vec2,
    viewport: Vec2,
) -> (Vec2, Option<f32>, Option<f32>) {
    let (fixed_w, fixed_h) = definite_size(world, boundary);
    let safe_vp_x = sanitize_viewport_axis(viewport.x);
    let safe_vp_y = sanitize_viewport_axis(viewport.y);
    let fallback_w = if fallback.x.is_finite() && fallback.x > 0.0 {
        fallback.x
    } else {
        safe_vp_x
    };
    let fallback_h = if fallback.y.is_finite() && fallback.y > 0.0 {
        fallback.y
    } else {
        safe_vp_y
    };
    let space = Vec2::new(fixed_w.unwrap_or(fallback_w), fixed_h.unwrap_or(fallback_h));
    (space, fixed_w, fixed_h)
}

fn measure_wrapped_leaf<F>(
    input: LayoutInput,
    style: &Style,
    id: Option<NodeId>,
    world: &UiWorld,
    measure_fn: &mut F,
    measured: &mut Vec<(NodeId, Vec2)>,
) -> LayoutOutput
where
    F: FnMut(NodeId, Option<f32>, taffy::Size<AvailableSpace>) -> Vec2,
{
    let Some(id) = id else {
        return measure_leaf(input, style, None, world);
    };
    let wraps = world
        .get(id)
        .is_some_and(|node| node.desc.has(NodeFlags::WRAP))
        && world.text(id).is_some();
    if !wraps {
        return measure_leaf(input, style, Some(id), world);
    }
    let known_width = input
        .known_dimensions
        .width
        .or(input.parent_size.width)
        .filter(|w| w.is_finite())
        .map(sanitize_non_negative);
    let available_space = taffy::Size {
        width: match input.available_space.width {
            AvailableSpace::Definite(v) => AvailableSpace::Definite(sanitize_non_negative(v)),
            other => other,
        },
        height: match input.available_space.height {
            AvailableSpace::Definite(v) => AvailableSpace::Definite(sanitize_non_negative(v)),
            other => other,
        },
    };
    let raw_intrinsic = measure_fn(id, known_width, available_space);
    let intrinsic = Vec2::new(
        sanitize_non_negative(raw_intrinsic.x),
        sanitize_non_negative(raw_intrinsic.y),
    );
    measured.push((id, intrinsic));
    let width = sanitize_non_negative(input.known_dimensions.width.unwrap_or(intrinsic.x));
    let height = sanitize_non_negative(input.known_dimensions.height.unwrap_or(intrinsic.y));
    LayoutOutput::from_outer_size(taffy::Size { width, height })
}

struct BoundaryTarget {
    id: NodeId,
    fixed_w: Option<f32>,
    fixed_h: Option<f32>,
}

fn commit_boundary_chunk(
    world: &mut UiWorld,
    rects: &mut FxHashMap<NodeId, Rect>,
    cache: &mut FxHashMap<NodeId, NodeSyncCache>,
    changed: &mut Vec<NodeId>,
    target: BoundaryTarget,
    chunk: &[(NodeId, Rect)],
    measured: &[(NodeId, Vec2)],
) -> u32 {
    let Some(placement) = world.get(target.id).map(|node| node.rect) else {
        return 0;
    };
    for &(id, size) in measured {
        if let Some(node) = world.get_mut(id) {
            node.measure = Some(size);
        }
        if let Some(cached) = cache.get_mut(&id) {
            cached.measure = Some(size);
        }
    }
    changed.clear();
    for &(id, r) in chunk {
        rects.insert(id, r);
        changed.push(id);
    }
    if let Some(rect) = rects.get_mut(&target.id) {
        rect.origin = placement.origin;
        if let Some(width) = target.fixed_w {
            rect.size.x = width;
        }
        if let Some(height) = target.fixed_h {
            rect.size.y = height;
        }
    }
    world.apply_rects_from(rects, changed, target.id);
    u32::try_from(chunk.len()).unwrap_or(u32::MAX)
}

struct IsolatedSolverScratch {
    tree: TaffyTree<NodeId>,
    order: Vec<NodeId>,
    stack: Vec<NodeId>,
    created: FxHashMap<NodeId, taffy::NodeId>,
    kids: Vec<taffy::NodeId>,
    out: Vec<(NodeId, Rect)>,
    measured: Vec<(NodeId, Vec2)>,
}

impl IsolatedSolverScratch {
    fn new() -> Self {
        Self {
            tree: new_taffy_tree(),
            order: Vec::new(),
            stack: Vec::new(),
            created: FxHashMap::default(),
            kids: Vec::new(),
            out: Vec::new(),
            measured: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.tree.clear();
        self.order.clear();
        self.stack.clear();
        self.created.clear();
        self.kids.clear();
        self.out.clear();
        self.measured.clear();
    }

    fn populate(&mut self, world: &UiWorld, root: NodeId) -> Option<taffy::NodeId> {
        self.out.clear();
        self.measured.clear();
        preorder_into(world, root, &mut self.order, &mut self.stack);
        if self.order.is_empty() {
            return None;
        }
        self.tree.clear();
        self.created.clear();
        self.created.reserve(self.order.len());
        for &id in &self.order {
            if let Ok(t) = self.tree.new_leaf_with_context(style_for(world, id), id) {
                self.created.insert(id, t);
            }
        }
        for &id in &self.order {
            let Some(&parent_t) = self.created.get(&id) else {
                continue;
            };
            self.kids.clear();
            self.kids.extend(
                world
                    .children(id)
                    .filter_map(|c| self.created.get(&c).copied()),
            );
            if !self.kids.is_empty() {
                let _ = self.tree.set_children(parent_t, &self.kids);
            }
        }
        self.created.get(&root).copied()
    }

    fn collect_out(&mut self) {
        self.out.clear();
        self.out.reserve(self.order.len());
        for &id in &self.order {
            if let Some(&t) = self.created.get(&id)
                && let Ok(l) = self.tree.layout(t)
            {
                self.out.push((id, rect_of(l)));
            }
        }
    }

    fn solve_in_place(&mut self, world: &UiWorld, root: NodeId, viewport: Vec2) {
        let Some(root_t) = self.populate(world, root) else {
            return;
        };
        let _ = self.tree.compute_layout_with_measure(
            root_t,
            available(viewport),
            |input: LayoutInput, _node: taffy::NodeId, ctx: Option<&mut NodeId>, style: &Style| {
                measure_leaf(input, style, ctx.map(|c| *c), world)
            },
        );
        self.collect_out();
    }

    fn solve_with_measurer_in_place<F>(
        &mut self,
        world: &UiWorld,
        root: NodeId,
        viewport: Vec2,
        measure_fn: &mut F,
    ) where
        F: FnMut(NodeId, Option<f32>, taffy::Size<AvailableSpace>) -> Vec2,
    {
        let Some(root_t) = self.populate(world, root) else {
            return;
        };
        let measured = &mut self.measured;
        let _ = self.tree.compute_layout_with_measure(
            root_t,
            available(viewport),
            |input: LayoutInput, _node: taffy::NodeId, ctx: Option<&mut NodeId>, style: &Style| {
                measure_wrapped_leaf(input, style, ctx.map(|c| *c), world, measure_fn, measured)
            },
        );
        self.collect_out();
    }
}

fn solve_isolated(world: &UiWorld, root: NodeId, viewport: Vec2) -> Vec<(NodeId, Rect)> {
    let mut scratch = IsolatedSolverScratch::new();
    scratch.solve_in_place(world, root, viewport);
    scratch.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc() -> &'static core::panic::Location<'static> {
        core::panic::Location::caller()
    }

    fn fixture() -> (UiWorld, NodeId, NodeId, NodeId) {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(400.0);
        w.node_mut(root).desc.height = Dim::px(300.0);
        let card = w.insert(
            root,
            RawNodeDesc::container()
                .size(200.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let label = w.insert(
            card,
            RawNodeDesc::text().flags(NodeFlags::MEASURE_TEXT),
            loc(),
        );
        w.node_mut(label).measure = Some(Vec2::new(80.0, 16.0));
        (w, root, card, label)
    }

    #[test]
    fn incremental_boundary_solve_preserves_the_boundary_origin() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(400.0);
        w.node_mut(root).desc.height = Dim::px(300.0);
        w.node_mut(root).desc.gap_row = 8.0;
        let first = w.insert(root, RawNodeDesc::container().size(200.0, 50.0), loc());
        let second = w.insert(root, RawNodeDesc::container().size(200.0, 50.0), loc());
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        let placement = engine.rect(second).expect("rect").origin;
        assert!(placement.y > 0.0, "the second row is not at the top");

        engine.solve_subtree(&mut w, second, Vec2::new(400.0, 300.0));
        let after = engine.rect(second).expect("rect");
        assert_eq!(
            after.origin, placement,
            "the boundary must keep the position its parent gave it"
        );
        assert_eq!(
            after.size,
            Vec2::new(200.0, 50.0),
            "the size is still taken"
        );
        assert_ne!(first, second);
    }

    #[test]
    fn sync_removes_deleted_world_nodes_from_taffy() {
        let (mut w, root, card, _label) = fixture();
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        let before = engine.node_count();
        assert!(before >= 3);

        w.remove(card);
        engine.sync(&w, root);
        assert!(
            engine.node_count() < before,
            "the removed node must not stay in the engine: {} vs {before}",
            engine.node_count()
        );
        assert!(engine.rect(card).is_none());
    }

    #[test]
    fn a_fixed_card_gets_its_exact_size() {
        let (mut w, root, card, _label) = fixture();
        let mut engine = LayoutEngine::new();
        let stats = engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        assert!(stats.nodes_visited >= 3);
        let rect = engine.rect(card).expect("card rect");
        assert_eq!(rect.size, Vec2::new(200.0, 100.0));
        assert_eq!(rect.origin, Vec2::ZERO);
        assert_eq!(w.node(card).rect.size, Vec2::new(200.0, 100.0));
    }

    #[test]
    fn column_flow_stacks_children_with_a_gap() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(200.0);
        w.node_mut(root).desc.height = Dim::px(200.0);
        w.node_mut(root).desc.gap_row = 8.0;
        let a = w.insert(root, RawNodeDesc::container().size(50.0, 20.0), loc());
        let b = w.insert(root, RawNodeDesc::container().size(50.0, 20.0), loc());
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(200.0, 200.0));
        assert_eq!(engine.rect(a).unwrap().origin, Vec2::new(0.0, 0.0));
        assert_eq!(engine.rect(b).unwrap().origin, Vec2::new(0.0, 28.0));
    }

    #[test]
    fn row_flow_uses_the_column_gap() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(200.0);
        w.node_mut(root).desc.height = Dim::px(40.0);
        w.node_mut(root).desc.direction = unbound_abi::FlexDirection::Row as u8;
        w.node_mut(root).desc.gap_column = 6.0;
        let a = w.insert(root, RawNodeDesc::container().size(30.0, 10.0), loc());
        let b = w.insert(root, RawNodeDesc::container().size(30.0, 10.0), loc());
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(200.0, 40.0));
        assert_eq!(engine.rect(a).unwrap().origin, Vec2::new(0.0, 0.0));
        assert_eq!(engine.rect(b).unwrap().origin, Vec2::new(36.0, 0.0));
    }

    #[test]
    fn flex_grow_distributes_the_remaining_space() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(300.0);
        w.node_mut(root).desc.height = Dim::px(50.0);
        w.node_mut(root).desc.direction = unbound_abi::FlexDirection::Row as u8;
        let mut left = RawNodeDesc::container();
        left.width = Dim::px(100.0);
        left.height = Dim::px(10.0);
        let a = w.insert(root, left, loc());
        let mut right = RawNodeDesc::container();
        right.width = Dim::px(0.0);
        right.height = Dim::px(10.0);
        right.flex_grow = 1.0;
        let b = w.insert(root, right, loc());
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(300.0, 50.0));
        assert_eq!(engine.rect(a).unwrap().size.x, 100.0);
        assert_eq!(engine.rect(b).unwrap().size.x, 200.0);
    }

    #[test]
    fn padding_shifts_the_content_box() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(100.0);
        w.node_mut(root).desc.height = Dim::px(100.0);
        w.node_mut(root).desc.padding = Edges::all(10.0);
        w.node_mut(root).desc.direction = unbound_abi::FlexDirection::Row as u8;
        let child = w.insert(root, RawNodeDesc::container().size(20.0, 20.0), loc());
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(100.0, 100.0));
        assert_eq!(engine.rect(child).unwrap().origin, Vec2::new(10.0, 10.0));
    }

    #[test]
    fn percentage_sizes_resolve_against_the_parent() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(200.0);
        w.node_mut(root).desc.height = Dim::px(100.0);
        w.node_mut(root).desc.direction = unbound_abi::FlexDirection::Row as u8;
        let half = w.insert(
            root,
            RawNodeDesc::container()
                .width(Dim::percent(50.0))
                .height(Dim::px(10.0)),
            loc(),
        );
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(200.0, 100.0));
        assert_eq!(engine.rect(half).unwrap().size.x, 100.0);
    }

    #[test]
    fn measured_text_sets_the_leaf_size() {
        let (mut w, root, card, label) = fixture();
        w.node_mut(card).desc.align_items = Align::FlexStart as u8;
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        let rect = engine.rect(label).expect("label rect");
        assert_eq!(rect.size, Vec2::new(80.0, 16.0));
    }

    #[test]
    fn absolute_positioning_uses_insets() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(200.0);
        w.node_mut(root).desc.height = Dim::px(200.0);
        let mut abs = RawNodeDesc::container().size(40.0, 40.0).absolute();
        abs.inset = Edges::trbl(10.0, 20.0, 0.0, 0.0);
        let child = w.insert(root, abs, loc());
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(200.0, 200.0));
        assert_eq!(engine.rect(child).unwrap().origin, Vec2::new(10.0, 20.0));
    }

    #[test]
    fn display_none_removes_the_node_from_flow() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(100.0);
        w.node_mut(root).desc.height = Dim::px(100.0);
        let a = w.insert(root, RawNodeDesc::container().size(10.0, 10.0), loc());
        let hidden = w.insert(
            root,
            RawNodeDesc::container()
                .size(10.0, 10.0)
                .display(unbound_abi::Display::None),
            loc(),
        );
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(100.0, 100.0));
        assert_eq!(engine.rect(hidden).unwrap().size, Vec2::ZERO);
        assert_eq!(engine.rect(a).unwrap().size, Vec2::new(10.0, 10.0));
    }

    #[test]
    fn incremental_solve_touches_only_the_boundary() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(600.0);
        w.node_mut(root).desc.height = Dim::px(400.0);
        let cards: Vec<NodeId> = (0..4)
            .map(|_| {
                w.insert(
                    root,
                    RawNodeDesc::container()
                        .size(100.0, 100.0)
                        .flags(NodeFlags::CLIP),
                    loc(),
                )
            })
            .collect();
        let labels: Vec<NodeId> = cards
            .iter()
            .map(|c| {
                let l = w.insert(*c, RawNodeDesc::text(), loc());
                w.node_mut(l).measure = Some(Vec2::new(40.0, 12.0));
                l
            })
            .collect();

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(600.0, 400.0));
        w.clear_dirty();

        w.mark_layout_dirty(labels[1]);
        let boundaries = w.dirty_boundaries();
        assert_eq!(boundaries, vec![cards[1]]);
        let stats = engine.solve_boundaries(&mut w, &boundaries, Vec2::new(600.0, 400.0));
        assert!(
            stats.nodes_visited <= 2,
            "only the card and its label should be visited, got {}",
            stats.nodes_visited
        );
        assert_eq!(w.node(cards[0]).rect.size, Vec2::new(100.0, 100.0));
    }

    #[test]
    fn multiple_boundaries_solve_in_parallel_with_identical_results() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(800.0);
        w.node_mut(root).desc.height = Dim::px(600.0);
        let cards: Vec<NodeId> = (0..6)
            .map(|_| {
                w.insert(
                    root,
                    RawNodeDesc::container()
                        .size(120.0, 80.0)
                        .flags(NodeFlags::CLIP),
                    loc(),
                )
            })
            .collect();
        for c in &cards {
            let l = w.insert(*c, RawNodeDesc::text(), loc());
            w.node_mut(l).measure = Some(Vec2::new(60.0, 14.0));
        }

        let mut full = LayoutEngine::new();
        full.solve(&mut w, root, Vec2::new(800.0, 600.0));
        let expected: Vec<Rect> = cards.iter().map(|c| full.rect(*c).unwrap()).collect();

        let mut parallel = LayoutEngine::new();
        parallel.sync(&w, root);
        let stats = parallel.solve_boundaries(&mut w, &cards, Vec2::new(800.0, 600.0));
        assert_eq!(stats.boundaries_solved, cards.len() as u32);
        for (card, want) in cards.iter().zip(expected) {
            let got = parallel.rect(*card).unwrap();
            assert_eq!(got.size, want.size, "size mismatch for {card:?}");
        }
    }

    #[test]
    fn solving_twice_is_idempotent() {
        let (mut w, root, card, _) = fixture();
        let mut engine = LayoutEngine::new();
        let first = engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        let r1 = engine.rect(card).unwrap();
        let second = engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        assert_eq!(engine.rect(card).unwrap(), r1);
        assert_eq!(first.nodes_visited, second.nodes_visited);
    }

    #[test]
    fn clear_resets_the_engine() {
        let (mut w, root, _, _) = fixture();
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        assert!(engine.node_count() > 0);
        engine.clear();
        assert_eq!(engine.node_count(), 0);
        assert!(engine.rect(root).is_none());
    }

    #[test]
    fn text_node_inside_a_card_does_not_resize_the_card() {
        let (mut w, root, card, label) = fixture();
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        w.node_mut(label).measure = Some(Vec2::new(900.0, 400.0));
        w.mark_layout_dirty(label);
        let boundaries = w.dirty_boundaries();
        engine.solve_boundaries(&mut w, &boundaries, Vec2::new(400.0, 300.0));
        assert_eq!(engine.rect(card).unwrap().size, Vec2::new(200.0, 100.0));
    }

    #[test]
    fn tag_specific_style_is_stable() {
        let mut w = UiWorld::new();
        let root = w.root();
        let t = w.insert(
            root,
            RawNodeDesc::text().flags(NodeFlags::MEASURE_TEXT),
            loc(),
        );
        let style = style_for(&w, t);
        assert_eq!(style.display, taffy::Display::Flex);
        assert_eq!(style.size.width, Dimension::auto());
    }

    #[test]
    fn an_incremental_solve_keeps_the_boundary_where_it_was() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(600.0);
        w.node_mut(root).desc.height = Dim::px(400.0);
        w.node_mut(root).desc.direction = unbound_abi::FlexDirection::Row as u8;
        let first = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let second = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let label = w.insert(second, RawNodeDesc::text(), loc());
        w.node_mut(label).measure = Some(Vec2::new(40.0, 12.0));

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(600.0, 400.0));
        let before = engine.rect(second).expect("second card");
        assert_eq!(
            before.origin,
            Vec2::new(100.0, 0.0),
            "the card is not at the origin"
        );

        w.node_mut(label).measure = Some(Vec2::new(80.0, 12.0));
        w.mark_layout_dirty(label);
        let boundaries = w.dirty_boundaries();
        assert_eq!(boundaries, vec![second]);
        engine.solve_boundaries(&mut w, &boundaries, Vec2::new(600.0, 400.0));

        let after = engine.rect(second).expect("second card");
        assert_eq!(
            after.origin, before.origin,
            "the incremental solve moved the boundary to the origin"
        );
        assert_eq!(w.node(second).rect.origin, before.origin);
        assert_eq!(w.node(first).rect.origin, Vec2::new(0.0, 0.0));
    }

    #[test]
    fn a_row_re_solved_inside_a_list_stays_at_its_index() {
        const ROWS: usize = 200;
        const ROW_HEIGHT: f32 = 32.0;

        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(1280.0);
        w.node_mut(root).desc.height = Dim::px(720.0);
        let list = w.insert(
            root,
            RawNodeDesc::text().size(1280.0, 600.0).column(),
            loc(),
        );
        let mut rows = Vec::with_capacity(ROWS);
        for _ in 0..ROWS {
            let mut desc = RawNodeDesc::text().size(1280.0, ROW_HEIGHT).row();
            desc.flex_shrink = 0.0;
            rows.push(w.insert(list, desc, loc()));
        }

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(1280.0, 720.0));
        let middle = rows[ROWS / 2];
        let expected = w.node(middle).rect.origin;
        assert_eq!(
            expected,
            Vec2::new(0.0, (ROWS / 2) as f32 * ROW_HEIGHT),
            "the row must start at its own index"
        );

        engine.solve_boundaries(&mut w, &[middle], Vec2::new(1280.0, 720.0));

        assert_eq!(
            w.node(middle).rect.origin,
            expected,
            "the re-solved row was teleported to the top of the list"
        );

        assert_eq!(
            w.node(rows[0]).rect.origin,
            Vec2::new(0.0, 0.0),
            "the first row must not have been displaced"
        );
    }

    #[test]
    fn a_fractional_size_grows_instead_of_collapsing_to_one_pixel() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(400.0);
        w.node_mut(root).desc.height = Dim::px(80.0);
        w.node_mut(root).desc.direction = FlexDirection::Row as u8;
        let mut first_desc = RawNodeDesc::container();
        first_desc.width = Dim::fr(1.0);
        first_desc.height = Dim::px(40.0);
        let mut second_desc = RawNodeDesc::container();
        second_desc.width = Dim::fr(2.0);
        second_desc.height = Dim::px(40.0);
        let first = w.insert(root, first_desc, loc());
        let second = w.insert(root, second_desc, loc());

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 80.0));
        let a = engine.rect(first).expect("rect").size.x;
        let b = engine.rect(second).expect("rect").size.x;
        assert!(a > 100.0, "1fr must not collapse to a pixel, got {a}");
        assert!(
            (b - 2.0 * a).abs() <= 1.0,
            "2fr must take twice 1fr: {a} / {b}"
        );
        assert!((a + b - 400.0).abs() <= 1.0, "{a} + {b} must fill the row");
    }

    #[test]
    fn baseline_alignment_is_not_folded_into_flex_start() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(400.0);
        w.node_mut(root).desc.height = Dim::px(100.0);
        w.node_mut(root).desc.direction = FlexDirection::Row as u8;
        w.node_mut(root).desc.align_items = Align::Baseline as u8;

        let mut tall_desc = RawNodeDesc::text();
        tall_desc.width = Dim::px(100.0);
        tall_desc.height = Dim::px(60.0);
        let tall = w.insert(root, tall_desc, loc());
        let mut short_desc = RawNodeDesc::text();
        short_desc.width = Dim::px(100.0);
        short_desc.height = Dim::px(20.0);
        let short = w.insert(root, short_desc, loc());

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 100.0));
        let a = engine.rect(tall).expect("rect");
        let b = engine.rect(short).expect("rect");
        assert!(
            b.origin.y > a.origin.y,
            "the shorter box must be pushed down onto the shared baseline"
        );
    }

    #[test]
    fn grid_item_placement_applies_to_non_grid_children() {
        let mut w = UiWorld::new();
        let root = w.root();
        let mut grid_desc = RawNodeDesc::container().size(300.0, 100.0);
        grid_desc.display = Display::Grid as u8;
        grid_desc.grid_cols = [
            Dim::fr(1.0),
            Dim::fr(1.0),
            Dim::fr(1.0),
            Dim::AUTO,
            Dim::AUTO,
            Dim::AUTO,
            Dim::AUTO,
            Dim::AUTO,
        ];
        grid_desc.grid_col_count = 3;
        grid_desc.grid_rows = [
            Dim::px(100.0),
            Dim::AUTO,
            Dim::AUTO,
            Dim::AUTO,
            Dim::AUTO,
            Dim::AUTO,
            Dim::AUTO,
            Dim::AUTO,
        ];
        grid_desc.grid_row_count = 1;
        w.set_desc(root, grid_desc);

        let mut item_desc = RawNodeDesc::container().size(80.0, 40.0);
        item_desc.grid_col_start = 3;
        item_desc.grid_col_span = 1;
        let item = w.insert(root, item_desc, loc());

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(300.0, 100.0));
        let r = engine.rect(item).expect("grid item rect");
        assert!(
            (r.origin.x - 200.0).abs() <= 1.0,
            "column 3 in a 3x100px grid must start near x=200, got {:?}",
            r
        );
    }

    #[test]
    fn incremental_sync_add_remove_and_unchanged_style_matches_fresh_solve() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(400.0);
        w.node_mut(root).desc.height = Dim::px(300.0);
        w.node_mut(root).desc.gap_row = 8.0;

        let a = w.insert(root, RawNodeDesc::container().size(200.0, 40.0), loc());
        let b = w.insert(root, RawNodeDesc::container().size(200.0, 50.0), loc());
        let c = w.insert(
            root,
            RawNodeDesc::text().flags(NodeFlags::MEASURE_TEXT),
            loc(),
        );
        w.node_mut(c).measure = Some(Vec2::new(100.0, 20.0));

        let mut engine = LayoutEngine::new();
        let viewport = Vec2::new(400.0, 300.0);
        engine.solve(&mut w, root, viewport);

        let before_a = engine.rect(a).expect("rect a");
        let before_b = engine.rect(b).expect("rect b");
        engine.solve(&mut w, root, viewport);
        assert_eq!(engine.rect(a), Some(before_a));
        assert_eq!(engine.rect(b), Some(before_b));

        w.remove(b);
        let d = w.insert(root, RawNodeDesc::container().size(180.0, 30.0), loc());
        w.node_mut(c).measure = Some(Vec2::new(120.0, 36.0));
        engine.solve(&mut w, root, viewport);

        assert!(engine.rect(b).is_none());
        assert_eq!(engine.node_count(), 4);

        let mut fresh = LayoutEngine::new();
        fresh.solve(&mut w, root, viewport);
        for id in [root, a, c, d] {
            assert_eq!(
                engine.rect(id),
                fresh.rect(id),
                "incremental sync rect mismatch for {id:?}"
            );
        }
    }

    #[test]
    fn sync_removing_absolute_node_stays_consistent_with_fresh_solve() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(300.0);
        w.node_mut(root).desc.height = Dim::px(200.0);

        let flow = w.insert(root, RawNodeDesc::container().size(120.0, 40.0), loc());
        let mut overlay_desc = RawNodeDesc::container().size(80.0, 30.0).absolute();
        overlay_desc.inset = Edges::trbl(12.0, 16.0, 0.0, 0.0);
        let overlay = w.insert(root, overlay_desc, loc());

        let mut engine = LayoutEngine::new();
        let viewport = Vec2::new(300.0, 200.0);
        engine.solve(&mut w, root, viewport);
        assert!(engine.rect(overlay).is_some());

        w.remove(overlay);
        engine.solve(&mut w, root, viewport);
        assert!(engine.rect(overlay).is_none());
        assert_eq!(engine.node_count(), 2);

        let mut fresh = LayoutEngine::new();
        fresh.solve(&mut w, root, viewport);
        assert_eq!(engine.rect(root), fresh.rect(root));
        assert_eq!(engine.rect(flow), fresh.rect(flow));
    }

    #[test]
    fn single_boundary_solve_does_not_poison_taffy_location_cache_on_subsequent_full_solve() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(600.0);
        w.node_mut(root).desc.height = Dim::px(200.0);
        w.node_mut(root).desc.direction = FlexDirection::Row as u8;
        w.node_mut(root).desc.gap_column = 10.0;

        let col0 = w.insert(
            root,
            RawNodeDesc::container()
                .size(150.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let col1 = w.insert(
            root,
            RawNodeDesc::container()
                .size(150.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let col2 = w.insert(
            root,
            RawNodeDesc::container()
                .size(150.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        assert!(w.node(col0).is_relayout_boundary());
        assert!(w.node(col1).is_relayout_boundary());
        assert!(w.node(col2).is_relayout_boundary());

        let inner_label = w.insert(
            col1,
            RawNodeDesc::text().flags(NodeFlags::MEASURE_TEXT),
            loc(),
        );
        w.node_mut(inner_label).measure = Some(Vec2::new(60.0, 16.0));

        let viewport = Vec2::new(600.0, 200.0);
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, viewport);
        w.clear_dirty();

        let expected_col0 = Vec2::new(0.0, 0.0);
        let expected_col1 = Vec2::new(160.0, 0.0);
        let expected_col2 = Vec2::new(320.0, 0.0);
        assert_eq!(w.node(col0).rect.origin, expected_col0);
        assert_eq!(w.node(col1).rect.origin, expected_col1);
        assert_eq!(w.node(col2).rect.origin, expected_col2);

        w.mark_layout_dirty(col1);
        let boundaries = w.dirty_boundaries();
        assert_eq!(boundaries, vec![col1]);
        engine.solve_boundaries(&mut w, &boundaries, viewport);
        assert_eq!(w.node(col1).rect.origin, expected_col1);

        engine.solve(&mut w, root, viewport);
        assert_eq!(
            engine.rect(col1).expect("col1 rect").origin,
            expected_col1,
            "single-boundary solve must not poison cached Taffy location for column 2"
        );
        assert_eq!(
            w.node(col1).rect.origin,
            expected_col1,
            "world rect origin for column 2 must stay at column 2 after full solve"
        );
        assert_eq!(w.node(col0).rect.origin, expected_col0);
        assert_eq!(w.node(col2).rect.origin, expected_col2);
    }

    #[test]
    fn fractional_boundary_full_and_incremental_solve_produce_identical_world_rects() {
        fn assert_rect_close(actual: Rect, expected: Rect, label: &str) {
            const EPS: f32 = 1e-4;
            assert!(
                (actual.origin.x - expected.origin.x).abs() < EPS
                    && (actual.origin.y - expected.origin.y).abs() < EPS
                    && (actual.size.x - expected.size.x).abs() < EPS
                    && (actual.size.y - expected.size.y).abs() < EPS,
                "{label} world_rect mismatch: actual={actual:?}, expected={expected:?}"
            );
        }

        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(800.0);
        w.node_mut(root).desc.height = Dim::px(600.0);
        w.node_mut(root).desc.padding = Edges::trbl(100.3, 50.7, 0.0, 0.0);

        let mut boundary_desc = RawNodeDesc::container()
            .size(143.4, 81.6)
            .flags(NodeFlags::CLIP);
        boundary_desc.justify = Justify::Center as u8;
        boundary_desc.align_items = Align::Center as u8;
        let boundary = w.insert(root, boundary_desc, loc());
        assert!(w.node(boundary).is_relayout_boundary());

        let centered = w.insert(boundary, RawNodeDesc::container().size(51.2, 23.4), loc());
        let mut progress_desc = RawNodeDesc::container().size(24.5, 4.0).absolute();
        progress_desc.inset = Edges::trbl(0.0, 77.6, 0.0, 0.0);
        let progress = w.insert(boundary, progress_desc, loc());

        let viewport = Vec2::new(800.0, 600.0);
        let mut engine = LayoutEngine::new();
        engine.solve_with_measurer(&mut w, root, viewport, |_, _, _| Vec2::ZERO);
        w.clear_dirty();

        let full_boundary = engine
            .world_rect(&w, boundary)
            .expect("boundary world_rect");
        let full_centered = engine
            .world_rect(&w, centered)
            .expect("centered world_rect");

        w.node_mut(progress).desc.width = Dim::px(88.7);
        w.mark_layout_dirty(progress);
        let boundaries = w.dirty_boundaries();
        assert_eq!(boundaries, vec![boundary]);
        engine.solve_boundaries_with_measurer(&mut w, &boundaries, viewport, |_, _, _| Vec2::ZERO);

        assert_rect_close(
            engine
                .world_rect(&w, boundary)
                .expect("boundary after measurer incremental"),
            full_boundary,
            "boundary (solve_boundaries_with_measurer)",
        );
        assert_rect_close(
            engine
                .world_rect(&w, centered)
                .expect("centered after measurer incremental"),
            full_centered,
            "centered (solve_boundaries_with_measurer)",
        );

        w.clear_dirty();
        w.node_mut(progress).desc.width = Dim::px(112.9);
        w.mark_layout_dirty(progress);
        let boundaries = w.dirty_boundaries();
        assert_eq!(boundaries, vec![boundary]);
        engine.solve_boundaries(&mut w, &boundaries, viewport);

        assert_rect_close(
            engine
                .world_rect(&w, boundary)
                .expect("boundary after incremental"),
            full_boundary,
            "boundary (solve_boundaries)",
        );
        assert_rect_close(
            engine
                .world_rect(&w, centered)
                .expect("centered after incremental"),
            full_centered,
            "centered (solve_boundaries)",
        );

        let inc_progress = engine
            .world_rect(&w, progress)
            .expect("progress after incremental");
        engine.solve_with_measurer(&mut w, root, viewport, |_, _, _| Vec2::ZERO);
        assert_rect_close(
            engine
                .world_rect(&w, boundary)
                .expect("boundary after second full"),
            full_boundary,
            "boundary (second full solve)",
        );
        assert_rect_close(
            engine
                .world_rect(&w, centered)
                .expect("centered after second full"),
            full_centered,
            "centered (second full solve)",
        );
        assert_rect_close(
            engine
                .world_rect(&w, progress)
                .expect("progress after second full"),
            inc_progress,
            "progress (second full solve)",
        );
    }

    #[test]
    fn fractional_multi_boundary_incremental_solve_matches_full_solve() {
        fn assert_rect_close(actual: Rect, expected: Rect, label: &str) {
            const EPS: f32 = 1e-4;
            assert!(
                (actual.origin.x - expected.origin.x).abs() < EPS
                    && (actual.origin.y - expected.origin.y).abs() < EPS
                    && (actual.size.x - expected.size.x).abs() < EPS
                    && (actual.size.y - expected.size.y).abs() < EPS,
                "{label} world_rect mismatch: actual={actual:?}, expected={expected:?}"
            );
        }

        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(800.0);
        w.node_mut(root).desc.height = Dim::px(600.0);
        w.node_mut(root).desc.direction = FlexDirection::Row as u8;
        w.node_mut(root).desc.padding = Edges::trbl(100.3, 50.7, 0.0, 0.0);
        w.node_mut(root).desc.gap_column = 11.4;

        let make_card = |w: &mut UiWorld| -> (NodeId, NodeId, NodeId) {
            let mut card_desc = RawNodeDesc::container()
                .size(143.4, 81.6)
                .flags(NodeFlags::CLIP);
            card_desc.justify = Justify::Center as u8;
            card_desc.align_items = Align::Center as u8;
            let card = w.insert(root, card_desc, loc());
            assert!(w.node(card).is_relayout_boundary());
            let centered = w.insert(card, RawNodeDesc::container().size(51.2, 23.4), loc());
            let mut bar_desc = RawNodeDesc::container().size(18.5, 4.0).absolute();
            bar_desc.inset = Edges::trbl(0.0, 77.6, 0.0, 0.0);
            let bar = w.insert(card, bar_desc, loc());
            (card, centered, bar)
        };

        let (card_a, centered_a, bar_a) = make_card(&mut w);
        let (card_b, centered_b, bar_b) = make_card(&mut w);

        let viewport = Vec2::new(800.0, 600.0);
        let mut engine = LayoutEngine::new();
        engine.solve_with_measurer(&mut w, root, viewport, |_, _, _| Vec2::ZERO);
        w.clear_dirty();

        let full_a = engine.world_rect(&w, card_a).expect("card_a");
        let full_ca = engine.world_rect(&w, centered_a).expect("centered_a");
        let full_b = engine.world_rect(&w, card_b).expect("card_b");
        let full_cb = engine.world_rect(&w, centered_b).expect("centered_b");

        w.node_mut(bar_a).desc.width = Dim::px(63.2);
        w.node_mut(bar_b).desc.width = Dim::px(97.8);
        w.mark_layout_dirty(bar_a);
        w.mark_layout_dirty(bar_b);
        let boundaries = w.dirty_boundaries();
        assert_eq!(boundaries.len(), 2);

        engine.solve_boundaries_with_measurer(&mut w, &boundaries, viewport, |_, _, _| Vec2::ZERO);
        assert_rect_close(
            engine.world_rect(&w, card_a).expect("card_a"),
            full_a,
            "card_a measurer",
        );
        assert_rect_close(
            engine.world_rect(&w, centered_a).expect("centered_a"),
            full_ca,
            "centered_a measurer",
        );
        assert_rect_close(
            engine.world_rect(&w, card_b).expect("card_b"),
            full_b,
            "card_b measurer",
        );
        assert_rect_close(
            engine.world_rect(&w, centered_b).expect("centered_b"),
            full_cb,
            "centered_b measurer",
        );

        engine.solve_boundaries(&mut w, &boundaries, viewport);
        assert_rect_close(
            engine.world_rect(&w, card_a).expect("card_a"),
            full_a,
            "card_a parallel",
        );
        assert_rect_close(
            engine.world_rect(&w, centered_a).expect("centered_a"),
            full_ca,
            "centered_a parallel",
        );
        assert_rect_close(
            engine.world_rect(&w, card_b).expect("card_b"),
            full_b,
            "card_b parallel",
        );
        assert_rect_close(
            engine.world_rect(&w, centered_b).expect("centered_b"),
            full_cb,
            "centered_b parallel",
        );
    }

    #[test]
    fn measure_fingerprint_change_triggers_taffy_remeasure_and_unchanged_skips_remeasure() {
        use std::cell::Cell;

        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(320.0);
        w.node_mut(root).desc.height = Dim::px(600.0);
        w.node_mut(root).desc.gap_row = 8.0;

        let mut text_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .flags(NodeFlags::WRAP);
        text_desc.min_width = Dim::px(0.0);
        text_desc.flex_shrink = 1.0;
        let text_node = w.insert(root, text_desc, loc());
        w.set_text(
            text_node,
            "Unchanged paragraph content for measure fingerprint relayout regression.",
        );
        w.set_measure_fingerprint(text_node, 1001);

        let sibling = w.insert(root, RawNodeDesc::container().size(200.0, 24.0), loc());

        let viewport = Vec2::new(320.0, 600.0);
        let mut engine = LayoutEngine::new();
        let measure_calls = Cell::new(0usize);
        let simulated_height = Cell::new(40.0_f32);

        engine.solve_with_measurer(&mut w, root, viewport, |id, known_w, _| {
            if id == text_node {
                measure_calls.set(measure_calls.get() + 1);
                let width = known_w.unwrap_or(320.0);
                return Vec2::new(width, simulated_height.get());
            }
            Vec2::ZERO
        });
        let calls_after_first = measure_calls.get();
        assert!(
            calls_after_first >= 1,
            "initial solve must measure text node"
        );
        let rect_first = engine.rect(text_node).expect("text_node rect");
        let sibling_first = engine.rect(sibling).expect("sibling rect");
        assert!(
            (rect_first.size.y - 40.0).abs() <= 0.5,
            "initial height should be 40px, got {}",
            rect_first.size.y
        );
        assert!(
            (sibling_first.origin.y - 48.0).abs() <= 0.5,
            "sibling should start at y=48px (40 + 8 gap), got {}",
            sibling_first.origin.y
        );

        w.set_measure_fingerprint(text_node, 1001);
        simulated_height.set(120.0);
        engine.solve_with_measurer(&mut w, root, viewport, |id, known_w, _| {
            if id == text_node {
                measure_calls.set(measure_calls.get() + 1);
                let width = known_w.unwrap_or(320.0);
                return Vec2::new(width, simulated_height.get());
            }
            Vec2::ZERO
        });
        assert_eq!(
            measure_calls.get(),
            calls_after_first,
            "unchanged measure_fingerprint must not trigger redundant Taffy remeasure"
        );
        assert!(
            (engine.rect(text_node).expect("text_node rect").size.y - 40.0).abs() <= 0.5,
            "cached height must remain 40px when fingerprint is unchanged"
        );

        w.set_measure_fingerprint(text_node, 2002);
        engine.solve_with_measurer(&mut w, root, viewport, |id, known_w, _| {
            if id == text_node {
                measure_calls.set(measure_calls.get() + 1);
                let width = known_w.unwrap_or(320.0);
                return Vec2::new(width, simulated_height.get());
            }
            Vec2::ZERO
        });
        assert!(
            measure_calls.get() > calls_after_first,
            "changing measure_fingerprint must trigger Taffy remeasure"
        );
        let rect_zoomed = engine.rect(text_node).expect("text_node zoomed rect");
        let sibling_zoomed = engine.rect(sibling).expect("sibling zoomed rect");
        assert!(
            (rect_zoomed.size.y - 120.0).abs() <= 0.5,
            "updated height should be 120px, got {}",
            rect_zoomed.size.y
        );
        assert!(
            (sibling_zoomed.origin.y - 128.0).abs() <= 0.5,
            "sibling must shift down to y=128px (120 + 8 gap), got {}",
            sibling_zoomed.origin.y
        );

        simulated_height.set(40.0);
        w.set_measure_fingerprint(text_node, 1001);
        engine.solve_with_measurer(&mut w, root, viewport, |id, known_w, _| {
            if id == text_node {
                measure_calls.set(measure_calls.get() + 1);
                let width = known_w.unwrap_or(320.0);
                return Vec2::new(width, simulated_height.get());
            }
            Vec2::ZERO
        });
        let rect_restored = engine.rect(text_node).expect("text_node restored rect");
        assert!(
            (rect_restored.size.y - 40.0).abs() <= 0.5,
            "restored height should return to 40px, got {}",
            rect_restored.size.y
        );
    }

    #[test]
    fn paint_only_desc_change_skips_taffy_remeasure_while_layout_change_updates() {
        use std::cell::Cell;

        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(320.0);
        w.node_mut(root).desc.height = Dim::px(200.0);

        let mut text_desc = RawNodeDesc::container()
            .width(Dim::px(160.0))
            .flags(NodeFlags::WRAP);
        text_desc.fill = 0x1122_33FF;
        let text_node = w.insert(root, text_desc, loc());
        w.set_text(text_node, "Stable wrapped text");

        let viewport = Vec2::new(320.0, 200.0);
        let mut engine = LayoutEngine::new();
        let measure_calls = Cell::new(0usize);

        engine.solve_with_measurer(&mut w, root, viewport, |id, known_w, _| {
            if id == text_node {
                measure_calls.set(measure_calls.get() + 1);
                return Vec2::new(known_w.unwrap_or(160.0), 32.0);
            }
            Vec2::ZERO
        });
        let calls_after_initial = measure_calls.get();
        assert!(calls_after_initial >= 1);

        w.node_mut(text_node).desc.fill = 0xFF00_00FF;
        w.node_mut(text_node).desc.opacity = 0.5;
        engine.solve_with_measurer(&mut w, root, viewport, |id, known_w, _| {
            if id == text_node {
                measure_calls.set(measure_calls.get() + 1);
                return Vec2::new(known_w.unwrap_or(160.0), 99.0);
            }
            Vec2::ZERO
        });
        assert_eq!(
            measure_calls.get(),
            calls_after_initial,
            "paint-only changes must not invalidate cached Taffy style"
        );
        assert_eq!(engine.rect(text_node).expect("rect").size.y, 32.0);

        w.node_mut(text_node).desc.width = Dim::px(240.0);
        engine.solve_with_measurer(&mut w, root, viewport, |id, known_w, _| {
            if id == text_node {
                measure_calls.set(measure_calls.get() + 1);
                return Vec2::new(known_w.unwrap_or(240.0), 48.0);
            }
            Vec2::ZERO
        });
        assert!(
            measure_calls.get() > calls_after_initial,
            "layout field changes must update Taffy style and trigger remeasure"
        );
        assert_eq!(
            engine.rect(text_node).expect("rect").size,
            Vec2::new(240.0, 48.0)
        );
    }

    #[test]
    fn subtree_sync_defers_global_dead_scan_until_full_tree_sync() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(400.0);
        w.node_mut(root).desc.height = Dim::px(300.0);
        let card_a = w.insert(
            root,
            RawNodeDesc::container()
                .size(150.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let card_b = w.insert(
            root,
            RawNodeDesc::container()
                .size(150.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        let count_before = engine.node_count();
        assert_eq!(count_before, 3);

        w.remove(card_b);
        engine.sync(&w, card_a);
        assert_eq!(
            engine.node_count(),
            count_before,
            "subtree sync should not scan unrelated nodes across the entire map"
        );

        engine.sync(&w, root);
        assert_eq!(engine.node_count(), 2);
        assert!(engine.rect(card_b).is_none());
    }

    #[test]
    fn solve_subtree_with_available_space_lets_unlocked_height_grow_and_shrink_on_wrap() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(800.0);
        w.node_mut(root).desc.height = Dim::px(600.0);

        let mut popup_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(300.0))
            .height(Dim::AUTO)
            .flags(NodeFlags::CLIP);
        popup_desc.max_height = Dim::px(500.0);
        let popup = w.insert(root, popup_desc, loc());

        let text_desc = RawNodeDesc::text()
            .width(Dim::percent(100.0))
            .height(Dim::AUTO)
            .flags(NodeFlags::WRAP);
        let text_node = w.insert(popup, text_desc, loc());
        w.set_text(text_node, "wrapped paragraph".to_owned());

        let measure_wrap =
            |_id: NodeId, known_w: Option<f32>, avail: taffy::Size<AvailableSpace>| {
                let max_w = known_w
                    .or(match avail.width {
                        AvailableSpace::Definite(v) => Some(v),
                        _ => None,
                    })
                    .unwrap_or(300.0)
                    .max(1.0);
                let lines = (1000.0 / max_w).ceil().max(1.0);
                Vec2::new(max_w, lines * 20.0)
            };

        let mut engine = LayoutEngine::new();
        engine.solve_with_measurer(&mut w, root, Vec2::new(800.0, 600.0), measure_wrap);
        let initial_h = engine.rect(popup).expect("initial popup rect").height();
        assert!(
            (initial_h - 80.0).abs() < 0.5,
            "initial wrapped height at 300dp width should be 80dp, got {initial_h}"
        );

        w.node_mut(popup).desc.width = Dim::px(150.0);
        w.node_mut(popup).desc.height = Dim::AUTO;
        w.node_mut(popup).desc.max_height = Dim::px(500.0);
        engine.solve_subtree_with_measurer_and_available_space(
            &mut w,
            popup,
            Vec2::new(800.0, 600.0),
            Vec2::new(800.0, 500.0),
            measure_wrap,
        );
        let taller_h = engine.rect(popup).expect("narrow popup rect").height();
        assert!(
            (taller_h - 140.0).abs() < 0.5,
            "unlocked height should grow to 140dp at 150dp width, got {taller_h}"
        );

        w.node_mut(popup).desc.width = Dim::px(500.0);
        engine.solve_subtree_with_measurer_and_available_space(
            &mut w,
            popup,
            Vec2::new(800.0, 600.0),
            Vec2::new(800.0, 500.0),
            measure_wrap,
        );
        let shorter_h = engine.rect(popup).expect("wide popup rect").height();
        assert!(
            (shorter_h - 40.0).abs() < 0.5,
            "unlocked height should shrink to 40dp at 500dp width, got {shorter_h}"
        );

        w.node_mut(popup).desc.width = Dim::px(20.0);
        engine.solve_subtree_with_measurer_and_available_space(
            &mut w,
            popup,
            Vec2::new(800.0, 600.0),
            Vec2::new(800.0, 500.0),
            measure_wrap,
        );
        let capped_h = engine.rect(popup).expect("capped popup rect").height();
        assert!(
            (capped_h - 500.0).abs() < 0.5,
            "unlocked height should cap at safe max_height 500dp, got {capped_h}"
        );
    }

    #[test]
    fn layout_worker_thread_count_is_clamped_to_1_through_4() {
        let cases = [
            (0usize, 1usize),
            (1, 1),
            (2, 1),
            (4, 1),
            (7, 1),
            (8, 2),
            (11, 2),
            (12, 3),
            (15, 3),
            (16, 4),
            (24, 4),
            (32, 4),
            (128, 4),
        ];
        for (cores, expected) in cases {
            let got = layout_worker_thread_count_for_cores(cores);
            assert_eq!(got, expected, "unexpected thread count for {cores} cores");
            assert!(
                (1..=4).contains(&got),
                "thread count {got} for {cores} cores must stay in 1..=4"
            );
        }
        let detected = detected_layout_worker_thread_count();
        assert!(
            (1..=4).contains(&detected),
            "detected thread count {detected} must stay in 1..=4"
        );
    }

    #[test]
    fn layout_thread_pool_has_bounded_thread_count() {
        let detected = detected_layout_worker_thread_count();
        if detected <= 1 {
            assert!(
                layout_thread_pool().is_none(),
                "low-core environment must skip layout thread pool initialization"
            );
            return;
        }
        let Some(pool) = layout_thread_pool() else {
            panic!("bounded layout thread pool failed to initialize");
        };
        let actual = pool.current_num_threads();
        assert!(
            (2..=4).contains(&actual),
            "bounded layout pool thread count {actual} must stay in 2..=4"
        );
    }

    #[test]
    fn solve_boundaries_single_boundary_solves_serially() {
        let viewport = Vec2::new(640.0, 480.0);
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(viewport.x);
        w.node_mut(root).desc.height = Dim::px(viewport.y);
        let card = w.insert(
            root,
            RawNodeDesc::container()
                .column()
                .size(200.0, 120.0)
                .padding(Edges::all(8.0))
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let child = w.insert(card, RawNodeDesc::container().size(100.0, 24.0), loc());

        let mut engine = LayoutEngine::new();
        let stats = engine.solve_boundaries(&mut w, &[card], viewport);
        assert_eq!(stats.boundaries_solved, 1);
        assert!(w.node(child).rect.size.x > 0.0);
        assert!(w.node(child).rect.size.y > 0.0);
    }

    #[test]
    fn solve_boundaries_parallel_matches_serial_results() {
        let viewport = Vec2::new(960.0, 720.0);
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(viewport.x);
        w.node_mut(root).desc.height = Dim::px(viewport.y * 2.0);

        let mut boundaries = Vec::new();
        let mut children = Vec::new();
        for i in 0..8 {
            let card_w = 160.0 + (i as f32) * 10.0;
            let card_h = 96.0 + (i as f32) * 6.0;
            let card = w.insert(
                root,
                RawNodeDesc::container()
                    .column()
                    .size(card_w, card_h)
                    .padding(Edges::all(8.0))
                    .gap(4.0)
                    .flags(NodeFlags::CLIP),
                loc(),
            );
            let child_a = w.insert(card, RawNodeDesc::text().size(80.0, 16.0), loc());
            w.node_mut(child_a).measure = Some(Vec2::new(80.0, 16.0));
            let child_b = w.insert(
                card,
                RawNodeDesc::container().size(card_w - 24.0, 28.0),
                loc(),
            );
            boundaries.push(card);
            children.push((card, vec![child_a, child_b]));
        }

        let mut full = LayoutEngine::new();
        full.solve(&mut w, root, viewport);

        let serial: Vec<(NodeId, Rect)> = boundaries
            .iter()
            .flat_map(|&b| {
                let (fixed_w, fixed_h) = definite_size(&w, b);
                let prev = w.node(b).rect.size;
                let space = Vec2::new(
                    fixed_w.unwrap_or(if prev.x > 0.0 { prev.x } else { viewport.x }),
                    fixed_h.unwrap_or(if prev.y > 0.0 { prev.y } else { viewport.y }),
                );
                let placement = w.node(b).rect;
                let mut chunk = solve_isolated(&w, b, space);
                for (id, rect) in &mut chunk {
                    if *id == b {
                        rect.origin = placement.origin;
                        if let Some(fw) = fixed_w {
                            rect.size.x = fw;
                        }
                        if let Some(fh) = fixed_h {
                            rect.size.y = fh;
                        }
                    }
                }
                chunk
            })
            .collect();

        let mut parallel = LayoutEngine::new();
        parallel.sync(&w, root);
        let stats = parallel.solve_boundaries(&mut w, &boundaries, viewport);
        assert_eq!(stats.boundaries_solved, boundaries.len() as u32);

        for (id, expected_rect) in serial {
            let Some(got_rect) = parallel.rect(id) else {
                panic!("missing parallel rect for {id:?}");
            };
            assert_eq!(got_rect, expected_rect, "rect mismatch for {id:?}");
        }

        for (card, kids) in children {
            let Some(want_card) = full.rect(card) else {
                panic!("missing full rect for {card:?}");
            };
            let Some(got_card) = parallel.rect(card) else {
                panic!("missing parallel rect for {card:?}");
            };
            assert_eq!(
                got_card.size, want_card.size,
                "card size mismatch for {card:?}"
            );
            for kid in kids {
                let Some(want_kid) = full.rect(kid) else {
                    panic!("missing full rect for {kid:?}");
                };
                let Some(got_kid) = parallel.rect(kid) else {
                    panic!("missing parallel rect for {kid:?}");
                };
                assert_eq!(got_kid, want_kid, "child rect mismatch for {kid:?}");
            }
        }
    }

    #[test]
    fn repeated_incremental_boundary_solves_reuse_scratch_cleanly() {
        let viewport = Vec2::new(640.0, 480.0);
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(viewport.x);
        w.node_mut(root).desc.height = Dim::px(viewport.y);

        let b1 = w.insert(
            root,
            RawNodeDesc::container()
                .column()
                .size(200.0, 120.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let t1 = w.insert(
            b1,
            RawNodeDesc::text().flags(NodeFlags::MEASURE_TEXT | NodeFlags::WRAP),
            loc(),
        );
        w.set_text(t1, "hello wrapped paragraph");

        let b2 = w.insert(
            root,
            RawNodeDesc::container()
                .column()
                .size(300.0, 160.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let c2a = w.insert(b2, RawNodeDesc::container().size(120.0, 32.0), loc());
        let c2b = w.insert(b2, RawNodeDesc::container().size(180.0, 40.0), loc());

        let measure = |_id: NodeId, width: Option<f32>, _avail: taffy::Size<AvailableSpace>| {
            let w = width.unwrap_or(200.0).max(40.0);
            let lines = (360.0 / w).ceil().max(1.0);
            Vec2::new(w.min(180.0), lines * 20.0)
        };

        let mut engine = LayoutEngine::new();
        engine.solve_with_measurer(&mut w, root, viewport, measure);

        engine.solve_subtree(&mut w, b2, viewport);
        engine.solve_subtree_with_measurer_and_available_space(
            &mut w,
            b1,
            viewport,
            Vec2::new(200.0, 120.0),
            measure,
        );
        w.node_mut(c2a).desc.height = Dim::px(48.0);
        engine.solve_subtree(&mut w, b2, viewport);

        let mut reference = LayoutEngine::new();
        reference.solve_with_measurer(&mut w, root, viewport, measure);

        for id in [b1, t1, b2, c2a, c2b] {
            assert_eq!(engine.rect(id), reference.rect(id), "mismatch for {id:?}");
        }
    }

    #[test]
    fn sync_removes_dead_non_absolute_nodes_without_dangling_children() {
        let viewport = Vec2::new(400.0, 300.0);
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(viewport.x);
        w.node_mut(root).desc.height = Dim::px(viewport.y);

        let a = w.insert(root, RawNodeDesc::container().size(100.0, 40.0), loc());
        let b = w.insert(root, RawNodeDesc::container().size(100.0, 60.0), loc());
        let c = w.insert(root, RawNodeDesc::container().size(100.0, 30.0), loc());

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, viewport);
        assert_eq!(engine.node_count(), 4);
        assert_eq!(engine.rect(c).expect("c rect").origin.y, 100.0);

        w.remove(b);
        engine.solve(&mut w, root, viewport);
        assert_eq!(engine.node_count(), 3);
        assert!(
            engine.rect(b).is_none(),
            "removed node rect must be cleared"
        );
        assert_eq!(engine.rect(a).expect("a rect").origin.y, 0.0);
        assert_eq!(engine.rect(c).expect("c rect").origin.y, 40.0);
    }

    #[test]
    fn non_finite_style_viewport_and_measure_outputs_produce_finite_rects() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(f32::NAN);
        w.node_mut(root).desc.height = Dim::px(f32::INFINITY);
        w.node_mut(root).desc.padding = Edges::all(f32::NAN);
        w.node_mut(root).desc = w.node(root).desc.gap(f32::INFINITY);

        let mut bad_child = RawNodeDesc::container();
        bad_child.width = Dim::px(f32::NEG_INFINITY);
        bad_child.height = Dim::percent(f32::NAN);
        bad_child.flex_grow = f32::NAN;
        bad_child.flex_shrink = f32::INFINITY;
        bad_child.aspect_ratio = f32::NAN;
        let child = w.insert(root, bad_child, loc());
        let text = w.insert(root, RawNodeDesc::text(), loc());

        let mut engine = LayoutEngine::new();
        let bad_measure = |_id: NodeId, _w: Option<f32>, _avail: taffy::Size<AvailableSpace>| {
            Vec2::new(f32::NAN, f32::INFINITY)
        };
        engine.solve_with_measurer(
            &mut w,
            root,
            Vec2::new(f32::NAN, f32::INFINITY),
            bad_measure,
        );
        engine.solve_with_measurer(&mut w, root, Vec2::new(400.0, 300.0), bad_measure);

        for id in [root, child, text] {
            let r = engine.rect(id).expect("finite rect");
            assert!(r.origin.x.is_finite() && r.origin.y.is_finite());
            assert!(r.size.x.is_finite() && r.size.y.is_finite());
            assert!(r.size.x >= 0.0 && r.size.y >= 0.0);
        }
    }

    #[test]
    fn grid_placement_saturates_near_i16_max_without_overflow() {
        let clamped = grid_placement(i16::MAX, u8::MAX);
        assert_eq!(
            clamped.start,
            taffy::GridPlacement::from_line_index(i16::MAX)
        );
        assert_eq!(clamped.end, taffy::GridPlacement::from_line_index(i16::MAX));

        let auto_span = grid_placement(0, 3);
        assert_eq!(auto_span.start, taffy::GridPlacement::Auto);
        assert_eq!(auto_span.end, taffy::GridPlacement::from_span(3));
    }

    #[test]
    fn nan_dimension_and_measure_do_not_thrash_layout_cache() {
        let viewport = Vec2::new(320.0, 240.0);
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(viewport.x);
        w.node_mut(root).desc.height = Dim::px(viewport.y);

        let mut desc = RawNodeDesc::container();
        desc.width = Dim::px(f32::NAN);
        desc.height = Dim::px(40.0);
        assert!(
            LayoutStyleKey::from_desc(&desc).matches_desc(&desc),
            "bitwise style key must treat unchanged NaN as equal"
        );
        let _child = w.insert(root, desc, loc());
        let text = w.insert(root, RawNodeDesc::text(), loc());
        w.node_mut(text).measure = Some(Vec2::new(f32::NAN, 20.0));

        let measure_calls = std::sync::atomic::AtomicUsize::new(0);
        let measure = |_id: NodeId, _w: Option<f32>, _avail: taffy::Size<AvailableSpace>| {
            measure_calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Vec2::new(f32::NAN, 20.0)
        };
        let mut engine = LayoutEngine::new();
        engine.solve_with_measurer(&mut w, root, viewport, &measure);
        let calls_after_first = measure_calls.load(std::sync::atomic::Ordering::Relaxed);
        engine.solve_with_measurer(&mut w, root, viewport, &measure);
        assert_eq!(
            measure_calls.load(std::sync::atomic::Ordering::Relaxed),
            calls_after_first,
            "unchanged NaN style/measure must hit cache without remeasuring"
        );
    }

    #[test]
    fn stale_node_id_in_subtree_and_boundary_solves_does_not_panic() {
        let viewport = Vec2::new(400.0, 300.0);
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(viewport.x);
        w.node_mut(root).desc.height = Dim::px(viewport.y);

        let keep = w.insert(root, RawNodeDesc::container().size(120.0, 50.0), loc());
        let doomed = w.insert(
            root,
            RawNodeDesc::container()
                .size(120.0, 50.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, viewport);
        let keep_before = engine.rect(keep).expect("keep rect");

        w.remove(doomed);
        engine.solve_subtree(&mut w, doomed, viewport);
        engine.solve_boundaries(&mut w, &[doomed], viewport);
        assert_eq!(engine.rect(keep), Some(keep_before));
    }

    fn assert_all_rects_finite_non_negative(engine: &LayoutEngine, ids: &[NodeId]) {
        for &id in ids {
            let rect = engine.rect(id).expect("node must have a layout rect");
            assert!(
                rect.origin.x.is_finite()
                    && rect.origin.y.is_finite()
                    && rect.size.x.is_finite()
                    && rect.size.y.is_finite(),
                "node {id:?} produced non-finite rect: {rect:?}"
            );
            assert!(
                rect.size.x >= 0.0 && rect.size.y >= 0.0,
                "node {id:?} produced negative size: {rect:?}"
            );
        }
    }

    #[test]
    fn degenerate_zero_negative_non_finite_and_extreme_constraints_flex_grid_block() {
        let bad_values = [
            0.0,
            -0.0,
            -1.0,
            -1000.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            f32::MIN,
        ];
        let viewports = [
            Vec2::new(0.0, 0.0),
            Vec2::new(-100.0, -50.0),
            Vec2::new(f32::NAN, f32::INFINITY),
            Vec2::new(f32::NEG_INFINITY, f32::MAX),
            Vec2::new(800.0, 600.0),
        ];

        for viewport in viewports {
            let mut w = UiWorld::new();
            let root = w.root();
            w.node_mut(root).desc.width = Dim::px(viewport.x);
            w.node_mut(root).desc.height = Dim::px(viewport.y);

            let mut all_ids = vec![root];
            for display in [Display::Flex, Display::Grid, Display::Block] {
                let mut container = RawNodeDesc::container();
                container.display = display as u8;
                container.width = Dim::px(f32::MAX);
                container.height = Dim::percent(f32::MAX);
                container.gap_column = f32::INFINITY;
                container.gap_row = -12.0;
                container.padding = Edges {
                    left: f32::NAN,
                    top: -8.0,
                    right: f32::INFINITY,
                    bottom: f32::MAX,
                };
                container.margin = Edges {
                    left: f32::NEG_INFINITY,
                    top: f32::NAN,
                    right: f32::MAX,
                    bottom: -4.0,
                };
                container.border_width = -3.0;
                if display == Display::Grid {
                    container.grid_col_count = 4;
                    container.grid_row_count = 3;
                    container.grid_cols[0] = Dim::px(-20.0);
                    container.grid_cols[1] = Dim::percent(f32::NAN);
                    container.grid_cols[2] = Dim::fr(f32::MAX);
                    container.grid_cols[3] = Dim::fr(f32::INFINITY);
                    container.grid_rows[0] = Dim::px(f32::MAX);
                    container.grid_rows[1] = Dim::percent(-50.0);
                    container.grid_rows[2] = Dim::fr(-2.0);
                }
                let box_id = w.insert(root, container, loc());
                all_ids.push(box_id);

                for &v in &bad_values {
                    let mut child = RawNodeDesc::container();
                    child.width = Dim::px(v);
                    child.height = Dim::px(v);
                    child.min_width = Dim::px(v);
                    child.min_height = Dim::px(v);
                    child.max_width = Dim::px(v);
                    child.max_height = Dim::px(v);
                    child.flex_grow = v;
                    child.flex_shrink = v;
                    child.flex_basis = Dim::percent(v);
                    child.grid_col_start = i16::MIN;
                    child.grid_col_span = u8::MAX;
                    let cid = w.insert(box_id, child, loc());
                    w.node_mut(cid).measure = Some(Vec2::new(v, v));
                    all_ids.push(cid);
                }
            }

            let mut engine = LayoutEngine::new();
            engine.solve(&mut w, root, viewport);
            assert_all_rects_finite_non_negative(&engine, &all_ids);
        }
    }

    #[test]
    fn extreme_aspect_ratios_produce_finite_non_negative_rects() {
        let ratios = [
            0.0,
            -2.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MIN_POSITIVE,
            1e-38,
            1e-6,
            1e-4,
            1e4,
            1e6,
            1e38,
            f32::MAX,
        ];
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(640.0);
        w.node_mut(root).desc.height = Dim::px(480.0);

        let mut ids = vec![root];
        for &ratio in &ratios {
            let mut fixed_w = RawNodeDesc::container();
            fixed_w.width = Dim::px(200.0);
            fixed_w.height = Dim::AUTO;
            fixed_w.aspect_ratio = ratio;
            ids.push(w.insert(root, fixed_w, loc()));

            let mut fixed_h = RawNodeDesc::container();
            fixed_h.width = Dim::AUTO;
            fixed_h.height = Dim::px(200.0);
            fixed_h.aspect_ratio = ratio;
            ids.push(w.insert(root, fixed_h, loc()));

            let mut huge_w = RawNodeDesc::container();
            huge_w.width = Dim::px(f32::MAX);
            huge_w.height = Dim::AUTO;
            huge_w.aspect_ratio = ratio;
            ids.push(w.insert(root, huge_w, loc()));
        }

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(640.0, 480.0));
        assert_all_rects_finite_non_negative(&engine, &ids);
    }

    #[test]
    fn negative_and_inverted_min_max_bounds_are_sanitized() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(400.0);
        w.node_mut(root).desc.height = Dim::px(300.0);

        let mut neg_bounds = RawNodeDesc::container();
        neg_bounds.min_width = Dim::px(-50.0);
        neg_bounds.min_height = Dim::px(-30.0);
        neg_bounds.max_width = Dim::px(-10.0);
        neg_bounds.max_height = Dim::px(-5.0);
        neg_bounds.width = Dim::px(100.0);
        neg_bounds.height = Dim::px(80.0);
        let neg_id = w.insert(root, neg_bounds, loc());

        let mut inverted = RawNodeDesc::container();
        inverted.min_width = Dim::px(180.0);
        inverted.max_width = Dim::px(60.0);
        inverted.min_height = Dim::px(90.0);
        inverted.max_height = Dim::px(30.0);
        let inv_id = w.insert(root, inverted, loc());

        let mut engine = LayoutEngine::new();
        engine.solve(&mut w, root, Vec2::new(400.0, 300.0));
        assert_all_rects_finite_non_negative(&engine, &[root, neg_id, inv_id]);

        let neg_rect = engine.rect(neg_id).expect("neg rect");
        assert_eq!(neg_rect.size, Vec2::new(0.0, 0.0));

        let inv_rect = engine.rect(inv_id).expect("inverted rect");
        assert!(inv_rect.size.x >= 180.0 - 0.01);
        assert!(inv_rect.size.y >= 90.0 - 0.01);
    }

    #[test]
    fn layout_solve_is_deterministic_under_degenerate_constraints() {
        fn build_world() -> (UiWorld, Vec<NodeId>) {
            let mut w = UiWorld::new();
            let root = w.root();
            w.node_mut(root).desc.width = Dim::px(360.0);
            w.node_mut(root).desc.height = Dim::px(240.0);
            w.node_mut(root).desc.gap_row = f32::NAN;
            let mut ids = vec![root];

            let mut grid = RawNodeDesc::container();
            grid.display = Display::Grid as u8;
            grid.grid_col_count = 3;
            grid.grid_cols[0] = Dim::fr(1.0);
            grid.grid_cols[1] = Dim::fr(f32::INFINITY);
            grid.grid_cols[2] = Dim::px(-10.0);
            let grid_id = w.insert(root, grid, loc());
            ids.push(grid_id);

            let mut item1 = RawNodeDesc::container();
            item1.width = Dim::px(120.0);
            item1.aspect_ratio = 1e-38;
            ids.push(w.insert(grid_id, item1, loc()));

            let mut item2 = RawNodeDesc::container();
            item2.width = Dim::px(f32::NAN);
            item2.height = Dim::px(50.0);
            item2.aspect_ratio = 1e38;
            ids.push(w.insert(grid_id, item2, loc()));

            let text = w.insert(root, RawNodeDesc::text().flags(NodeFlags::WRAP), loc());
            w.set_text(text, "wrapped");
            ids.push(text);
            (w, ids)
        }

        let (mut w1, ids1) = build_world();
        let (mut w2, ids2) = build_world();
        let mut e1 = LayoutEngine::new();
        let mut e2 = LayoutEngine::new();
        let viewport = Vec2::new(360.0, 240.0);
        let measure = |_id: NodeId, known_w: Option<f32>, _avail: taffy::Size<AvailableSpace>| {
            let w = known_w.unwrap_or(100.0);
            Vec2::new(w.min(120.0), 32.0)
        };
        let root1 = w1.root();
        let root2 = w2.root();
        e1.solve_with_measurer(&mut w1, root1, viewport, measure);
        e2.solve_with_measurer(&mut w2, root2, viewport, measure);

        for (&a, &b) in ids1.iter().zip(ids2.iter()) {
            let ra = e1.rect(a).expect("rect a");
            let rb = e2.rect(b).expect("rect b");
            assert_eq!(ra.origin.x.to_bits(), rb.origin.x.to_bits());
            assert_eq!(ra.origin.y.to_bits(), rb.origin.y.to_bits());
            assert_eq!(ra.size.x.to_bits(), rb.size.x.to_bits());
            assert_eq!(ra.size.y.to_bits(), rb.size.y.to_bits());
        }
    }

    #[test]
    fn measure_wrapped_leaf_sanitizes_degenerate_measurer_inputs_and_outputs() {
        let mut w = UiWorld::new();
        let root = w.root();
        w.node_mut(root).desc.width = Dim::px(f32::NAN);
        w.node_mut(root).desc.height = Dim::px(f32::NEG_INFINITY);

        let text = w.insert(root, RawNodeDesc::text().flags(NodeFlags::WRAP), loc());
        w.set_text(text, "degenerate text");
        w.node_mut(text).desc.width = Dim::px(-20.0);

        let mut engine = LayoutEngine::new();
        engine.solve_with_measurer(
            &mut w,
            root,
            Vec2::new(f32::NAN, -10.0),
            |_id, known_w, avail| {
                if let Some(w_val) = known_w {
                    assert!(w_val.is_finite() && w_val >= 0.0);
                }
                if let AvailableSpace::Definite(v) = avail.width {
                    assert!(v.is_finite() && v >= 0.0);
                }
                if let AvailableSpace::Definite(v) = avail.height {
                    assert!(v.is_finite() && v >= 0.0);
                }
                Vec2::new(f32::NAN, f32::NEG_INFINITY)
            },
        );
        assert_all_rects_finite_non_negative(&engine, &[root, text]);
    }
}
