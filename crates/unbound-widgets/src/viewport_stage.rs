
use serde::{Deserialize, Serialize};
use unbound_gpu::HdrChannelMode;
use unbound_gpu::data::{PrimType, SubElement};
use unbound_input::{HitRegion, UI_LAYER};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_world::DirtyFlags;

use crate::primitive::{instance, outlined_exempt};
use crate::splitter_bar::splitter_cursor;
use crate::workspace_chrome::WorkspaceDockingPreviewSpec;
use crate::{ScrollAxis, WidgetOutput};

pub const MAX_STAGE_PANES: usize = 64;
pub const STAGE_MIN_WEIGHT: f32 = 0.15;
pub const STAGE_MAX_WEIGHT: f32 = 0.85;
pub const STAGE_MIN_PANE_WIDTH_DP: f32 = 120.0;
pub const STAGE_MIN_PANE_HEIGHT_DP: f32 = 90.0;
pub const STAGE_NARROW_FOCUS_THRESHOLD_DP: f32 = 96.0;
pub const STAGE_SIBLING_OVERLAP_TOLERANCE_PX: f32 = 0.5;
pub const STAGE_DROP_EDGE_RATIO: f32 = 0.25;
pub const WIPE_OVERLAY_DEFAULT_Z: u16 = 740;
pub const VIEWPORT_CHROME_CAPSULE_HEIGHT_DP: f32 = 24.0;
pub const VIEWPORT_CHROME_CAPSULE_TOP_INSET_DP: f32 = 6.0;
pub const VIEWPORT_CHROME_ACTION_BUTTON_SIZE_DP: f32 = 20.0;
pub const VIEWPORT_CHROME_ACTION_GAP_DP: f32 = 2.0;
pub const VIEWPORT_CHROME_CAPSULE_PADDING_X_DP: f32 = 4.0;
pub const VIEWPORT_CHROME_BADGE_HEIGHT_DP: f32 = 18.0;
pub const VIEWPORT_CHROME_BADGE_INSET_DP: f32 = 6.0;
pub const VIEWPORT_CHROME_BADGE_MIN_WIDTH_DP: f32 = 22.0;
pub const VIEWPORT_CHROME_BADGE_GAP_DP: f32 = 4.0;

#[inline]
const fn default_max_stage_panes() -> usize {
    MAX_STAGE_PANES
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct StagePaneId(pub u64);

impl StagePaneId {
    #[inline]
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CanvasWorldKind {
    #[default]
    SingleItem,
    LinearFilmstrip,
    FreeformBoard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum InteractionPolicy {
    #[default]
    ReadOnlyInspect,
    EditableBoard,
}

impl InteractionPolicy {
    #[inline]
    #[must_use]
    pub const fn left_drag_pans_viewport(self) -> bool {
        matches!(self, Self::ReadOnlyInspect)
    }

    #[inline]
    #[must_use]
    pub const fn allows_element_transform(self) -> bool {
        matches!(self, Self::EditableBoard)
    }

    #[inline]
    #[must_use]
    pub const fn space_left_drag_pans_viewport(self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportBackdropEffect {
    pub blur_enabled: bool,
    pub blur_radius: f32,
    pub darken_alpha: f32,
}

impl Default for ViewportBackdropEffect {
    fn default() -> Self {
        Self {
            blur_enabled: false,
            blur_radius: 0.0,
            darken_alpha: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewportTilingMode {
    #[default]
    Off,
    Horizontal,
    Vertical,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewportFilterMode {
    #[default]
    Auto,
    Bilinear,
    Nearest,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportEffect {
    pub backdrop: ViewportBackdropEffect,
    pub tiling: ViewportTilingMode,
    pub filter: ViewportFilterMode,
    pub channel_mode: HdrChannelMode,
    pub pixel_grid_enabled: bool,
    pub alpha_checkerboard: bool,
}

impl Default for ViewportEffect {
    fn default() -> Self {
        Self {
            backdrop: ViewportBackdropEffect::default(),
            tiling: ViewportTilingMode::Off,
            filter: ViewportFilterMode::Auto,
            channel_mode: HdrChannelMode::Rgba,
            pixel_grid_enabled: true,
            alpha_checkerboard: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasViewportSpec {
    pub pane_id: StagePaneId,
    pub world_kind: CanvasWorldKind,
    pub effect: ViewportEffect,
    pub interaction: InteractionPolicy,
    pub dual_source_active: bool,
}

impl CanvasViewportSpec {
    #[must_use]
    pub fn read_only_single(pane_id: StagePaneId) -> Self {
        Self {
            pane_id,
            world_kind: CanvasWorldKind::SingleItem,
            effect: ViewportEffect::default(),
            interaction: InteractionPolicy::ReadOnlyInspect,
            dual_source_active: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StageAxis {
    #[default]
    RowsFirst,
    ColsFirst,
}

impl StageAxis {
    #[inline]
    #[must_use]
    pub const fn cross(self) -> Self {
        match self {
            Self::RowsFirst => Self::ColsFirst,
            Self::ColsFirst => Self::RowsFirst,
        }
    }

    #[inline]
    #[must_use]
    pub const fn divider_is_vertical(self) -> bool {
        matches!(self, Self::ColsFirst)
    }

    #[inline]
    fn rect_extent(self, rect: Rect) -> f32 {
        match self {
            Self::RowsFirst => rect.size.y,
            Self::ColsFirst => rect.size.x,
        }
    }

    #[inline]
    fn rect_origin(self, rect: Rect) -> f32 {
        match self {
            Self::RowsFirst => rect.origin.y,
            Self::ColsFirst => rect.origin.x,
        }
    }

    #[inline]
    fn min_pane_extent(self, min_pane_size: Vec2) -> f32 {
        match self {
            Self::RowsFirst => min_pane_size.y.max(1.0),
            Self::ColsFirst => min_pane_size.x.max(1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StagePreset {
    #[default]
    Single,
    SideBySide,
    TopBottom,
    Grid1x3,
    Grid3x1,
    Grid2x2,
    Grid2x3,
    Grid3x2,
    Grid3x3,
    MainWithSideStack,
    OverviewDetail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SplitNode {
    Leaf(StagePaneId),
    Split {
        axis: StageAxis,
        children: Vec<SplitChild>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitChild {
    pub weight: f32,
    pub node: SplitNode,
}

impl SplitChild {
    #[must_use]
    pub const fn leaf(weight: f32, pane_id: StagePaneId) -> Self {
        Self {
            weight,
            node: SplitNode::Leaf(pane_id),
        }
    }

    #[must_use]
    pub const fn subtree(weight: f32, node: SplitNode) -> Self {
        Self { weight, node }
    }
}

impl SplitNode {
    #[must_use]
    pub fn grid(rows: usize, cols: usize, pane_ids: &[StagePaneId]) -> Option<Self> {
        let clamped: Vec<StagePaneId> = pane_ids.iter().copied().take(MAX_STAGE_PANES).collect();
        if clamped.is_empty() {
            return None;
        }
        let rows = rows.max(1);
        let cols = cols.max(1);
        if clamped.len() == 1 || (rows == 1 && cols == 1) {
            return Some(Self::Leaf(clamped[0]));
        }
        if rows == 1 {
            return Some(Self::even_split(StageAxis::ColsFirst, &clamped));
        }
        if cols == 1 {
            return Some(Self::even_split(StageAxis::RowsFirst, &clamped));
        }
        let mut row_children = Vec::new();
        let mut cursor = 0usize;
        for _ in 0..rows {
            if cursor >= clamped.len() {
                break;
            }
            let end = (cursor + cols).min(clamped.len());
            let slice = &clamped[cursor..end];
            let row_node = if slice.len() == 1 {
                Self::Leaf(slice[0])
            } else {
                Self::even_split(StageAxis::ColsFirst, slice)
            };
            row_children.push(SplitChild::subtree(1.0, row_node));
            cursor = end;
        }
        if row_children.len() == 1 {
            Some(row_children.remove(0).node)
        } else {
            let w = 1.0 / row_children.len() as f32;
            for child in &mut row_children {
                child.weight = w;
            }
            Some(Self::Split {
                axis: StageAxis::RowsFirst,
                children: row_children,
            })
        }
    }

    #[must_use]
    pub fn even_split(axis: StageAxis, pane_ids: &[StagePaneId]) -> Self {
        if pane_ids.len() <= 1 {
            return Self::Leaf(pane_ids.first().copied().unwrap_or(StagePaneId(1)));
        }
        let w = 1.0 / pane_ids.len() as f32;
        Self::Split {
            axis,
            children: pane_ids
                .iter()
                .copied()
                .map(|id| SplitChild::leaf(w, id))
                .collect(),
        }
    }

    #[must_use]
    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { children, .. } => children.iter().map(|c| c.node.pane_count()).sum(),
        }
    }

    pub fn collect_pane_ids(&self, out: &mut Vec<StagePaneId>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { children, .. } => {
                for child in children {
                    child.node.collect_pane_ids(out);
                }
            }
        }
    }

    pub fn normalize(&mut self) {
        if let Self::Split { axis, children } = self {
            let parent_axis = *axis;
            let mut flattened = Vec::with_capacity(children.len());
            for mut child in std::mem::take(children) {
                child.node.normalize();
                let parent_w = sanitize_positive_weight(child.weight);
                match child.node {
                    Self::Split {
                        axis: child_axis,
                        children: grand_children,
                    } => {
                        if grand_children.is_empty() {
                            continue;
                        }
                        if child_axis == parent_axis {
                            let grand_sum: f32 = grand_children
                                .iter()
                                .map(|g| sanitize_positive_weight(g.weight))
                                .sum::<f32>()
                                .max(1e-6);
                            for grand in grand_children {
                                let w =
                                    parent_w * (sanitize_positive_weight(grand.weight) / grand_sum);
                                flattened.push(SplitChild {
                                    weight: w,
                                    node: grand.node,
                                });
                            }
                        } else {
                            flattened.push(SplitChild {
                                weight: parent_w,
                                node: Self::Split {
                                    axis: child_axis,
                                    children: grand_children,
                                },
                            });
                        }
                    }
                    leaf => {
                        flattened.push(SplitChild {
                            weight: parent_w,
                            node: leaf,
                        });
                    }
                }
            }
            *children = flattened;
            if children.is_empty() {
                return;
            }
            if children.len() == 1 {
                let only = children.remove(0).node;
                *self = only;
                return;
            }
            let sum: f32 = children
                .iter()
                .map(|c| sanitize_positive_weight(c.weight))
                .sum();
            let inv = if sum > 1e-6 {
                1.0 / sum
            } else {
                1.0 / children.len().max(1) as f32
            };
            for child in children.iter_mut() {
                child.weight = sanitize_positive_weight(child.weight) * inv;
            }
        }
    }

    #[must_use]
    pub fn contains_pane(&self, target: StagePaneId) -> bool {
        match self {
            Self::Leaf(id) => *id == target,
            Self::Split { children, .. } => children.iter().any(|c| c.node.contains_pane(target)),
        }
    }

    fn swap_leaves(&mut self, a: StagePaneId, b: StagePaneId) {
        match self {
            Self::Leaf(id) => {
                if *id == a {
                    *id = b;
                } else if *id == b {
                    *id = a;
                }
            }
            Self::Split { children, .. } => {
                for child in children {
                    child.node.swap_leaves(a, b);
                }
            }
        }
    }

    fn replace_leaf(&mut self, target: StagePaneId, replacement: StagePaneId) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                *id = replacement;
                true
            }
            Self::Leaf(_) => false,
            Self::Split { children, .. } => {
                for child in children {
                    if child.node.replace_leaf(target, replacement) {
                        return true;
                    }
                }
                false
            }
        }
    }

    #[must_use]
    pub fn min_extent_along(&self, axis: StageAxis, gap: f32, min_pane_size: Vec2) -> f32 {
        match self {
            Self::Leaf(_) => axis.min_pane_extent(min_pane_size),
            Self::Split {
                axis: node_axis,
                children,
            } => {
                if children.is_empty() {
                    return 0.0;
                }
                if *node_axis == axis {
                    let sum: f32 = children
                        .iter()
                        .map(|c| c.node.min_extent_along(axis, gap, min_pane_size))
                        .sum();
                    sum + gap * children.len().saturating_sub(1) as f32
                } else {
                    children
                        .iter()
                        .map(|c| c.node.min_extent_along(axis, gap, min_pane_size))
                        .fold(0.0_f32, f32::max)
                }
            }
        }
    }

    fn get_mut_at_path(&mut self, path: &[usize]) -> Option<&mut Self> {
        let mut cur = self;
        for &idx in path {
            match cur {
                Self::Split { children, .. } => {
                    cur = &mut children.get_mut(idx)?.node;
                }
                Self::Leaf(_) => return None,
            }
        }
        Some(cur)
    }

    fn split_leaf(&mut self, target: StagePaneId, axis: StageAxis, new_pane: StagePaneId) -> bool {
        self.split_leaf_oriented(target, axis, new_pane, false)
    }

    fn split_leaf_oriented(
        &mut self,
        target: StagePaneId,
        axis: StageAxis,
        new_pane: StagePaneId,
        before: bool,
    ) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                let children = if before {
                    vec![
                        SplitChild::leaf(0.5, new_pane),
                        SplitChild::leaf(0.5, target),
                    ]
                } else {
                    vec![
                        SplitChild::leaf(0.5, target),
                        SplitChild::leaf(0.5, new_pane),
                    ]
                };
                *self = Self::Split { axis, children };
                true
            }
            Self::Leaf(_) => false,
            Self::Split {
                axis: node_axis,
                children,
            } => {
                if *node_axis == axis
                    && let Some(pos) = children
                        .iter()
                        .position(|c| matches!(c.node, Self::Leaf(id) if id == target))
                {
                    let half = sanitize_positive_weight(children[pos].weight) * 0.5;
                    children[pos].weight = half;
                    let insert_idx = if before { pos } else { pos + 1 };
                    children.insert(insert_idx, SplitChild::leaf(half, new_pane));
                    return true;
                }
                for child in children.iter_mut() {
                    if child.node.split_leaf_oriented(target, axis, new_pane, before) {
                        return true;
                    }
                }
                false
            }
        }
    }

    fn remove_leaf(&mut self, target: StagePaneId) -> RemoveLeafResult {
        match self {
            Self::Leaf(id) if *id == target => RemoveLeafResult::RemoveSelf,
            Self::Leaf(_) => RemoveLeafResult::NotFound,
            Self::Split { children, .. } => {
                for idx in 0..children.len() {
                    match children[idx].node.remove_leaf(target) {
                        RemoveLeafResult::NotFound => continue,
                        RemoveLeafResult::Removed => {
                            self.normalize();
                            return RemoveLeafResult::Removed;
                        }
                        RemoveLeafResult::RemoveSelf => {
                            children.remove(idx);
                            if children.is_empty() {
                                return RemoveLeafResult::RemoveSelf;
                            }
                            self.normalize();
                            return RemoveLeafResult::Removed;
                        }
                    }
                }
                RemoveLeafResult::NotFound
            }
        }
    }
}

enum RemoveLeafResult {
    NotFound,
    Removed,
    RemoveSelf,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct DividerPath {
    pub node_path: Vec<usize>,
    pub after_child_index: usize,
}

impl DividerPath {
    #[must_use]
    pub const fn new(node_path: Vec<usize>, after_child_index: usize) -> Self {
        Self {
            node_path,
            after_child_index,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageBand {
    pub weight: f32,
    pub pane_ids: Vec<StagePaneId>,
    pub cell_weights: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DividerTarget {
    PrimaryBand {
        band_index: usize,
    },
    InnerCell {
        band_index: usize,
        cell_index: usize,
    },
}

impl DividerTarget {
    #[must_use]
    pub fn to_path(self) -> DividerPath {
        match self {
            Self::PrimaryBand { band_index } => DividerPath::new(Vec::new(), band_index),
            Self::InnerCell {
                band_index,
                cell_index,
            } => DividerPath::new(vec![band_index], cell_index),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolvedPaneRect {
    pub pane_id: StagePaneId,
    pub rect: Rect,
    pub narrow_focus_hint: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SolvedDivider {
    pub path: DividerPath,
    pub target: Option<DividerTarget>,
    pub rect: Rect,
    pub is_vertical: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SolvedStageLayout {
    pub panes: Vec<SolvedPaneRect>,
    pub dividers: Vec<SolvedDivider>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StageDropZone {
    Left,
    Right,
    Top,
    Bottom,
    CenterSwap,
    CenterReplace,
}

impl StageDropZone {
    #[inline]
    #[must_use]
    pub const fn is_center(self) -> bool {
        matches!(self, Self::CenterSwap | Self::CenterReplace)
    }

    #[inline]
    #[must_use]
    pub const fn split_axis(self) -> Option<StageAxis> {
        match self {
            Self::Left | Self::Right => Some(StageAxis::ColsFirst),
            Self::Top | Self::Bottom => Some(StageAxis::RowsFirst),
            Self::CenterSwap | Self::CenterReplace => None,
        }
    }

    #[inline]
    #[must_use]
    pub const fn inserts_before(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }
}

#[must_use]
pub fn hit_test_drop_zone(pane_rect: Rect, pointer: Vec2, alt_held: bool) -> Option<StageDropZone> {
    if !pane_rect.size.x.is_finite()
        || !pane_rect.size.y.is_finite()
        || pane_rect.size.x <= 0.0
        || pane_rect.size.y <= 0.0
        || !pane_rect.contains_point(pointer)
    {
        return None;
    }
    let nx = ((pointer.x - pane_rect.origin.x) / pane_rect.size.x).clamp(0.0, 1.0);
    let ny = ((pointer.y - pane_rect.origin.y) / pane_rect.size.y).clamp(0.0, 1.0);
    let edge = STAGE_DROP_EDGE_RATIO;
    let far = 1.0 - edge;
    if nx >= edge && nx <= far && ny >= edge && ny <= far {
        return Some(if alt_held {
            StageDropZone::CenterReplace
        } else {
            StageDropZone::CenterSwap
        });
    }
    let dist_left = nx;
    let dist_right = 1.0 - nx;
    let dist_top = ny;
    let dist_bottom = 1.0 - ny;
    let min_x = dist_left.min(dist_right);
    let min_y = dist_top.min(dist_bottom);
    if min_x <= min_y {
        if dist_left <= dist_right {
            Some(StageDropZone::Left)
        } else {
            Some(StageDropZone::Right)
        }
    } else if dist_top <= dist_bottom {
        Some(StageDropZone::Top)
    } else {
        Some(StageDropZone::Bottom)
    }
}

#[must_use]
pub fn compute_drop_preview_rect(target_rect: Rect, zone: StageDropZone) -> Rect {
    if !target_rect.size.x.is_finite()
        || !target_rect.size.y.is_finite()
        || target_rect.size.x <= 0.0
        || target_rect.size.y <= 0.0
    {
        return Rect::new(target_rect.origin.x, target_rect.origin.y, 0.0, 0.0);
    }
    let half_w = target_rect.size.x * 0.5;
    let half_h = target_rect.size.y * 0.5;
    match zone {
        StageDropZone::Left => Rect::new(
            target_rect.origin.x,
            target_rect.origin.y,
            half_w,
            target_rect.size.y,
        ),
        StageDropZone::Right => Rect::new(
            target_rect.origin.x + half_w,
            target_rect.origin.y,
            half_w,
            target_rect.size.y,
        ),
        StageDropZone::Top => Rect::new(
            target_rect.origin.x,
            target_rect.origin.y,
            target_rect.size.x,
            half_h,
        ),
        StageDropZone::Bottom => Rect::new(
            target_rect.origin.x,
            target_rect.origin.y + half_h,
            target_rect.size.x,
            half_h,
        ),
        StageDropZone::CenterSwap | StageDropZone::CenterReplace => target_rect,
    }
}

#[must_use]
pub fn compute_drop_preview_spec(
    target_rect: Rect,
    zone: StageDropZone,
) -> WorkspaceDockingPreviewSpec {
    WorkspaceDockingPreviewSpec {
        rect: compute_drop_preview_rect(target_rect, zone),
        is_nest: zone.is_center(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageLayout {
    pub preset: StagePreset,
    pub root: Option<SplitNode>,
    pub min_pane_size: Vec2,
    pub weights_dirty: bool,
    #[serde(default = "default_max_stage_panes")]
    pub max_panes: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageLayoutPreset {
    pub name: String,
    pub layout: StageLayout,
}

impl StageLayoutPreset {
    #[must_use]
    pub fn new(name: impl Into<String>, mut layout: StageLayout) -> Self {
        if let Some(root) = &mut layout.root {
            root.normalize();
        }
        Self {
            name: name.into(),
            layout,
        }
    }

    #[must_use]
    pub fn from_layout(name: impl Into<String>, layout: &StageLayout) -> Self {
        Self::new(name, layout.clone())
    }

    #[must_use]
    pub fn to_layout(&self) -> StageLayout {
        let mut layout = self.layout.clone();
        if let Some(root) = &mut layout.root {
            root.normalize();
        }
        layout
    }

    #[must_use]
    pub fn into_layout(mut self) -> StageLayout {
        if let Some(root) = &mut self.layout.root {
            root.normalize();
        }
        self.layout
    }

    #[must_use]
    pub fn pane_count(&self) -> usize {
        self.layout.pane_count()
    }
}

impl Default for StageLayout {
    fn default() -> Self {
        Self::from_preset(StagePreset::Single, &[StagePaneId(1)])
    }
}

impl StageLayout {
    #[must_use]
    pub fn from_preset(preset: StagePreset, pane_ids: &[StagePaneId]) -> Self {
        let clamped: Vec<StagePaneId> = pane_ids.iter().copied().take(MAX_STAGE_PANES).collect();
        let root = match preset {
            StagePreset::Single => clamped.first().copied().map(SplitNode::Leaf),
            StagePreset::SideBySide | StagePreset::OverviewDetail => {
                SplitNode::grid(1, 2, &clamped)
            }
            StagePreset::TopBottom => SplitNode::grid(2, 1, &clamped),
            StagePreset::Grid1x3 => SplitNode::grid(1, 3, &clamped),
            StagePreset::Grid3x1 => SplitNode::grid(3, 1, &clamped),
            StagePreset::Grid2x2 => SplitNode::grid(2, 2, &clamped),
            StagePreset::Grid2x3 => SplitNode::grid(2, 3, &clamped),
            StagePreset::Grid3x2 => SplitNode::grid(3, 2, &clamped),
            StagePreset::Grid3x3 => SplitNode::grid(3, 3, &clamped),
            StagePreset::MainWithSideStack => Self::build_main_with_side_stack(&clamped, 0.65),
        };
        let mut layout = Self {
            preset,
            root,
            min_pane_size: Vec2::new(STAGE_MIN_PANE_WIDTH_DP, STAGE_MIN_PANE_HEIGHT_DP),
            weights_dirty: false,
            max_panes: MAX_STAGE_PANES,
        };
        if let Some(node) = &mut layout.root {
            node.normalize();
        }
        layout
    }

    #[must_use]
    pub fn single(pane: StagePaneId) -> Self {
        Self::from_preset(StagePreset::Single, &[pane])
    }

    #[must_use]
    pub fn grid_1x2(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::SideBySide, panes)
    }

    #[must_use]
    pub fn grid_2x1(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::TopBottom, panes)
    }

    #[must_use]
    pub fn grid_1x3(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid1x3, panes)
    }

    #[must_use]
    pub fn grid_3x1(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid3x1, panes)
    }

    #[must_use]
    pub fn grid_2x2(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid2x2, panes)
    }

    #[must_use]
    pub fn grid_2x3(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid2x3, panes)
    }

    #[must_use]
    pub fn grid_3x2(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid3x2, panes)
    }

    #[must_use]
    pub fn grid_3x3(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid3x3, panes)
    }

    #[must_use]
    pub fn main_with_side_stack(panes: &[StagePaneId], main_ratio: f32) -> Self {
        let clamped: Vec<StagePaneId> = panes.iter().copied().take(MAX_STAGE_PANES).collect();
        let mut layout = Self {
            preset: StagePreset::MainWithSideStack,
            root: Self::build_main_with_side_stack(&clamped, main_ratio),
            min_pane_size: Vec2::new(STAGE_MIN_PANE_WIDTH_DP, STAGE_MIN_PANE_HEIGHT_DP),
            weights_dirty: false,
            max_panes: MAX_STAGE_PANES,
        };
        if let Some(node) = &mut layout.root {
            node.normalize();
        }
        layout
    }

    #[must_use]
    pub fn overview_detail(overview: StagePaneId, detail: StagePaneId) -> Self {
        Self::from_preset(StagePreset::OverviewDetail, &[overview, detail])
    }

    fn build_main_with_side_stack(panes: &[StagePaneId], main_ratio: f32) -> Option<SplitNode> {
        if panes.is_empty() {
            return None;
        }
        if panes.len() == 1 {
            return Some(SplitNode::Leaf(panes[0]));
        }
        let main_w = if main_ratio.is_finite() {
            main_ratio.clamp(STAGE_MIN_WEIGHT, STAGE_MAX_WEIGHT)
        } else {
            0.65
        };
        let side_w = (1.0 - main_w).max(STAGE_MIN_WEIGHT);
        let side_node = SplitNode::even_split(StageAxis::RowsFirst, &panes[1..]);
        Some(SplitNode::Split {
            axis: StageAxis::ColsFirst,
            children: vec![
                SplitChild::leaf(main_w, panes[0]),
                SplitChild::subtree(side_w, side_node),
            ],
        })
    }

    #[must_use]
    pub const fn with_min_pane_size(mut self, min_pane_size: Vec2) -> Self {
        self.min_pane_size = min_pane_size;
        self
    }

    #[must_use]
    pub const fn with_max_panes(mut self, limit: usize) -> Self {
        self.max_panes = if limit == 0 { 1 } else { limit };
        self
    }

    #[must_use]
    pub fn pane_count(&self) -> usize {
        self.root.as_ref().map_or(0, SplitNode::pane_count)
    }

    #[must_use]
    pub fn pane_ids(&self) -> Vec<StagePaneId> {
        let mut out = Vec::with_capacity(self.pane_count());
        if let Some(root) = &self.root {
            root.collect_pane_ids(&mut out);
        }
        out
    }

    #[must_use]
    pub fn max_panes_for_bounds(&self, bounds: Rect, divider_gap: f32) -> usize {
        let gap = sanitize_gap(divider_gap);
        let min_w = self.min_pane_size.x.max(1.0);
        let min_h = self.min_pane_size.y.max(1.0);
        let cols = (((bounds.size.x.max(0.0) + gap) / (min_w + gap)).floor() as usize).max(1);
        let rows = (((bounds.size.y.max(0.0) + gap) / (min_h + gap)).floor() as usize).max(1);
        cols.saturating_mul(rows).clamp(1, self.max_panes.max(1))
    }

    #[must_use]
    pub fn can_split_pane(
        &self,
        target: StagePaneId,
        axis: StageAxis,
        bounds: Rect,
        divider_gap: f32,
    ) -> bool {
        if self.pane_count() >= self.max_panes_for_bounds(bounds, divider_gap) {
            return false;
        }
        let gap = sanitize_gap(divider_gap);
        let solved = self.solve(bounds, gap);
        let Some(pane) = solved.panes.iter().find(|p| p.pane_id == target) else {
            return false;
        };
        let min_needed = axis.min_pane_extent(self.min_pane_size) * 2.0 + gap;
        axis.rect_extent(pane.rect) + 1e-3 >= min_needed
    }

    pub fn split_pane(
        &mut self,
        target: StagePaneId,
        axis: StageAxis,
        new_pane: StagePaneId,
        bounds: Rect,
        divider_gap: f32,
    ) -> bool {
        if !self.can_split_pane(target, axis, bounds, divider_gap) {
            return false;
        }
        let Some(root) = &mut self.root else {
            return false;
        };
        if root.split_leaf(target, axis, new_pane) {
            root.normalize();
            true
        } else {
            false
        }
    }

    pub fn remove_pane(&mut self, target: StagePaneId) -> bool {
        let Some(root) = &mut self.root else {
            return false;
        };
        match root.remove_leaf(target) {
            RemoveLeafResult::NotFound => false,
            RemoveLeafResult::Removed => true,
            RemoveLeafResult::RemoveSelf => {
                self.root = None;
                true
            }
        }
    }

    pub fn swap_panes(&mut self, a: StagePaneId, b: StagePaneId) -> bool {
        if a == b {
            return false;
        }
        let Some(root) = &mut self.root else {
            return false;
        };
        if !root.contains_pane(a) || !root.contains_pane(b) {
            return false;
        }
        root.swap_leaves(a, b);
        true
    }

    pub fn replace_pane(&mut self, target: StagePaneId, replacement: StagePaneId) -> bool {
        if target == replacement {
            return false;
        }
        let Some(root) = &self.root else {
            return false;
        };
        if !root.contains_pane(target) {
            return false;
        }
        let had_replacement = root.contains_pane(replacement);
        if had_replacement {
            let _ = self.remove_pane(replacement);
        }
        let Some(root) = &mut self.root else {
            return false;
        };
        let replaced = root.replace_leaf(target, replacement);
        if replaced {
            root.normalize();
        }
        replaced
    }

    pub fn insert_pane_at_zone(
        &mut self,
        target: StagePaneId,
        new_pane: StagePaneId,
        zone: StageDropZone,
        bounds: Rect,
        divider_gap: f32,
    ) -> bool {
        if target == new_pane {
            return false;
        }
        match zone {
            StageDropZone::CenterSwap => self.swap_panes(new_pane, target),
            StageDropZone::CenterReplace => self.replace_pane(target, new_pane),
            StageDropZone::Left
            | StageDropZone::Right
            | StageDropZone::Top
            | StageDropZone::Bottom => {
                let Some(axis) = zone.split_axis() else {
                    return false;
                };
                if self.root.as_ref().is_some_and(|r| r.contains_pane(new_pane)) {
                    return self.move_pane_to_zone(new_pane, target, zone, bounds, divider_gap);
                }
                if !self.can_split_pane(target, axis, bounds, divider_gap) {
                    return false;
                }
                let Some(root) = &mut self.root else {
                    return false;
                };
                if root.split_leaf_oriented(target, axis, new_pane, zone.inserts_before()) {
                    root.normalize();
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn move_pane_to_zone(
        &mut self,
        source: StagePaneId,
        target: StagePaneId,
        zone: StageDropZone,
        bounds: Rect,
        divider_gap: f32,
    ) -> bool {
        if source == target {
            return false;
        }
        let Some(root) = &self.root else {
            return false;
        };
        if !root.contains_pane(target) {
            return false;
        }
        match zone {
            StageDropZone::CenterSwap => self.swap_panes(source, target),
            StageDropZone::CenterReplace => self.replace_pane(target, source),
            StageDropZone::Left
            | StageDropZone::Right
            | StageDropZone::Top
            | StageDropZone::Bottom => {
                let Some(axis) = zone.split_axis() else {
                    return false;
                };
                let mut next = self.clone();
                if next.root.as_ref().is_some_and(|r| r.contains_pane(source))
                    && !next.remove_pane(source)
                {
                    return false;
                }
                if !next.can_split_pane(target, axis, bounds, divider_gap) {
                    return false;
                }
                let Some(next_root) = &mut next.root else {
                    return false;
                };
                if !next_root.split_leaf_oriented(target, axis, source, zone.inserts_before()) {
                    return false;
                }
                next_root.normalize();
                *self = next;
                true
            }
        }
    }

    pub fn drag_divider(
        &mut self,
        path: &DividerPath,
        delta_px: f32,
        bounds: Rect,
        divider_gap: f32,
    ) -> bool {
        if !delta_px.is_finite() || delta_px.abs() < 1e-5 {
            return false;
        }
        let gap = sanitize_gap(divider_gap);
        let Some(node_bounds) = self.resolve_node_bounds(&path.node_path, bounds, gap) else {
            return false;
        };
        let min_pane_size = self.min_pane_size;
        let Some(root) = &mut self.root else {
            return false;
        };
        let Some(SplitNode::Split { axis, children }) = root.get_mut_at_path(&path.node_path)
        else {
            return false;
        };
        let i = path.after_child_index;
        if i + 1 >= children.len() {
            return false;
        }
        let total_weight: f32 = children
            .iter()
            .map(|c| sanitize_positive_weight(c.weight))
            .sum::<f32>()
            .max(1e-6);
        let avail_px =
            (axis.rect_extent(node_bounds) - gap * children.len().saturating_sub(1) as f32)
                .max(1.0);
        let delta_weight = (delta_px / avail_px) * total_weight;

        let w_left = sanitize_positive_weight(children[i].weight);
        let w_right = sanitize_positive_weight(children[i + 1].weight);
        let pair_sum = w_left + w_right;
        if pair_sum <= 1e-6 {
            return false;
        }

        let min_left_px = children[i].node.min_extent_along(*axis, gap, min_pane_size);
        let min_right_px = children[i + 1]
            .node
            .min_extent_along(*axis, gap, min_pane_size);
        let min_left_w = ((min_left_px / avail_px) * total_weight).max(pair_sum * STAGE_MIN_WEIGHT);
        let min_right_w =
            ((min_right_px / avail_px) * total_weight).max(pair_sum * STAGE_MIN_WEIGHT);

        let (new_left, new_right) = if min_left_w + min_right_w >= pair_sum {
            let ratio = min_left_w / (min_left_w + min_right_w).max(1e-6);
            (pair_sum * ratio, pair_sum * (1.0 - ratio))
        } else {
            let clamped_left = (w_left + delta_weight).clamp(min_left_w, pair_sum - min_right_w);
            (clamped_left, pair_sum - clamped_left)
        };

        if (new_left - w_left).abs() < 1e-6 {
            return false;
        }
        children[i].weight = new_left;
        children[i + 1].weight = new_right;
        self.weights_dirty = true;
        true
    }

    pub fn set_divider_pair_ratio(&mut self, path: &DividerPath, left_ratio: f32) -> bool {
        let Some(root) = &mut self.root else {
            return false;
        };
        let Some(SplitNode::Split { children, .. }) = root.get_mut_at_path(&path.node_path) else {
            return false;
        };
        let i = path.after_child_index;
        if i + 1 >= children.len() {
            return false;
        }
        let ratio = if left_ratio.is_finite() {
            left_ratio.clamp(STAGE_MIN_WEIGHT, STAGE_MAX_WEIGHT)
        } else {
            0.5
        };
        let pair_sum = sanitize_positive_weight(children[i].weight)
            + sanitize_positive_weight(children[i + 1].weight);
        children[i].weight = pair_sum * ratio;
        children[i + 1].weight = pair_sum * (1.0 - ratio);
        self.weights_dirty = true;
        true
    }

    pub fn reset_divider_even(&mut self, path: &DividerPath) -> bool {
        self.set_divider_pair_ratio(path, 0.5)
    }

    pub fn set_divider_ratio(&mut self, target: DividerTarget, ratio: f32) {
        let _ = self.set_divider_pair_ratio(&target.to_path(), ratio);
    }

    pub fn reset_weights(&mut self) {
        fn reset_node(node: &mut SplitNode) {
            if let SplitNode::Split { children, .. } = node {
                let w = 1.0 / children.len().max(1) as f32;
                for child in children.iter_mut() {
                    child.weight = w;
                    reset_node(&mut child.node);
                }
            }
        }
        if let Some(root) = &mut self.root {
            reset_node(root);
        }
        self.weights_dirty = false;
    }

    #[must_use]
    pub fn hit_test_divider(
        &self,
        bounds: Rect,
        divider_gap: f32,
        pointer: Vec2,
        hit_slop_dp: f32,
    ) -> Option<SolvedDivider> {
        let slop = hit_slop_dp.max(0.0);
        let solved = self.solve(bounds, divider_gap);
        solved.dividers.into_iter().find(|div| {
            let expanded = if div.is_vertical {
                Rect::new(
                    div.rect.origin.x - slop,
                    div.rect.origin.y,
                    div.rect.size.x + slop * 2.0,
                    div.rect.size.y,
                )
            } else {
                Rect::new(
                    div.rect.origin.x,
                    div.rect.origin.y - slop,
                    div.rect.size.x,
                    div.rect.size.y + slop * 2.0,
                )
            };
            expanded.contains_point(pointer)
        })
    }

    #[must_use]
    pub fn hit_test_pane(
        &self,
        bounds: Rect,
        divider_gap: f32,
        pointer: Vec2,
    ) -> Option<StagePaneId> {
        self.solve(bounds, divider_gap)
            .panes
            .into_iter()
            .find(|pane| pane.rect.contains_point(pointer))
            .map(|pane| pane.pane_id)
    }

    #[must_use]
    pub fn to_legacy_bands(&self) -> Vec<StageBand> {
        let Some(root) = &self.root else {
            return Vec::new();
        };
        match root {
            SplitNode::Leaf(id) => vec![StageBand {
                weight: 1.0,
                pane_ids: vec![*id],
                cell_weights: vec![1.0],
            }],
            SplitNode::Split { children, .. } => children
                .iter()
                .map(|child| match &child.node {
                    SplitNode::Leaf(id) => StageBand {
                        weight: child.weight,
                        pane_ids: vec![*id],
                        cell_weights: vec![1.0],
                    },
                    SplitNode::Split {
                        children: inner, ..
                    } => {
                        let mut pane_ids = Vec::new();
                        let mut cell_weights = Vec::new();
                        for ic in inner {
                            match &ic.node {
                                SplitNode::Leaf(id) => {
                                    pane_ids.push(*id);
                                    cell_weights.push(ic.weight);
                                }
                                other => {
                                    let mut nested = Vec::new();
                                    other.collect_pane_ids(&mut nested);
                                    let each = ic.weight / nested.len().max(1) as f32;
                                    for id in nested {
                                        pane_ids.push(id);
                                        cell_weights.push(each);
                                    }
                                }
                            }
                        }
                        StageBand {
                            weight: child.weight,
                            pane_ids,
                            cell_weights,
                        }
                    }
                })
                .collect(),
        }
    }

    #[must_use]
    pub fn solve(&self, bounds: Rect, divider_gap: f32) -> SolvedStageLayout {
        let mut out = SolvedStageLayout::default();
        if !bounds.size.x.is_finite()
            || !bounds.size.y.is_finite()
            || bounds.size.x <= 0.0
            || bounds.size.y <= 0.0
        {
            return out;
        }
        let Some(root) = &self.root else {
            return out;
        };
        let gap = sanitize_gap(divider_gap);
        let mut path_buf = Vec::new();
        solve_node_recursive(root, bounds, gap, &mut path_buf, &mut out);
        out
    }

    fn resolve_node_bounds(&self, path: &[usize], bounds: Rect, gap: f32) -> Option<Rect> {
        let mut cur_node = self.root.as_ref()?;
        let mut cur_rect = bounds;
        for &target_idx in path {
            let SplitNode::Split { axis, children } = cur_node else {
                return None;
            };
            if target_idx >= children.len() {
                return None;
            }
            let total_w: f32 = children
                .iter()
                .map(|c| sanitize_positive_weight(c.weight))
                .sum::<f32>()
                .max(1e-6);
            let total_extent = axis.rect_extent(cur_rect);
            let avail = (total_extent - gap * children.len().saturating_sub(1) as f32).max(0.0);
            let mut cursor = axis.rect_origin(cur_rect);
            for (idx, child) in children.iter().enumerate() {
                let extent = if idx + 1 == children.len() {
                    (axis.rect_origin(cur_rect) + total_extent - cursor).max(0.0)
                } else {
                    avail * (sanitize_positive_weight(child.weight) / total_w)
                };
                if idx == target_idx {
                    cur_rect = match axis {
                        StageAxis::RowsFirst => {
                            Rect::new(cur_rect.origin.x, cursor, cur_rect.size.x, extent)
                        }
                        StageAxis::ColsFirst => {
                            Rect::new(cursor, cur_rect.origin.y, extent, cur_rect.size.y)
                        }
                    };
                    cur_node = &child.node;
                    break;
                }
                cursor += extent + gap;
            }
        }
        Some(cur_rect)
    }
}

#[inline]
fn sanitize_positive_weight(w: f32) -> f32 {
    if w.is_finite() && w > 1e-4 { w } else { 1.0 }
}

#[inline]
fn sanitize_gap(gap: f32) -> f32 {
    if gap.is_finite() && gap >= 0.0 {
        gap
    } else {
        0.0
    }
}

fn solve_node_recursive(
    node: &SplitNode,
    bounds: Rect,
    gap: f32,
    path_buf: &mut Vec<usize>,
    out: &mut SolvedStageLayout,
) {
    match node {
        SplitNode::Leaf(pane_id) => {
            out.panes.push(SolvedPaneRect {
                pane_id: *pane_id,
                rect: bounds,
                narrow_focus_hint: bounds.size.x < STAGE_NARROW_FOCUS_THRESHOLD_DP
                    || bounds.size.y < STAGE_NARROW_FOCUS_THRESHOLD_DP,
            });
        }
        SplitNode::Split { axis, children } => {
            let count = children.len();
            if count == 0 {
                return;
            }
            let total_w: f32 = children
                .iter()
                .map(|c| sanitize_positive_weight(c.weight))
                .sum::<f32>()
                .max(1e-6);
            let total_extent = axis.rect_extent(bounds);
            let avail = (total_extent - gap * count.saturating_sub(1) as f32).max(0.0);
            let mut cursor = axis.rect_origin(bounds);

            for (ci, child) in children.iter().enumerate() {
                let extent = if ci + 1 == count {
                    (axis.rect_origin(bounds) + total_extent - cursor).max(0.0)
                } else {
                    avail * (sanitize_positive_weight(child.weight) / total_w)
                };
                let child_rect = match axis {
                    StageAxis::RowsFirst => {
                        Rect::new(bounds.origin.x, cursor, bounds.size.x, extent)
                    }
                    StageAxis::ColsFirst => {
                        Rect::new(cursor, bounds.origin.y, extent, bounds.size.y)
                    }
                };
                path_buf.push(ci);
                solve_node_recursive(&child.node, child_rect, gap, path_buf, out);
                path_buf.pop();

                cursor += extent;
                if ci + 1 < count {
                    let div_rect = match axis {
                        StageAxis::RowsFirst => {
                            Rect::new(bounds.origin.x, cursor, bounds.size.x, gap)
                        }
                        StageAxis::ColsFirst => {
                            Rect::new(cursor, bounds.origin.y, gap, bounds.size.y)
                        }
                    };
                    let legacy_target = match path_buf.as_slice() {
                        [] => Some(DividerTarget::PrimaryBand { band_index: ci }),
                        [band_index] => Some(DividerTarget::InnerCell {
                            band_index: *band_index,
                            cell_index: ci,
                        }),
                        _ => None,
                    };
                    out.dividers.push(SolvedDivider {
                        path: DividerPath::new(path_buf.clone(), ci),
                        target: legacy_target,
                        rect: div_rect,
                        is_vertical: axis.divider_is_vertical(),
                    });
                    cursor += gap;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ViewportChromeAction {
    Drag,
    Split,
    ToggleSync,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewportChromeCorner {
    TopLeft,
    TopRight,
    #[default]
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ViewportStatusBadgeKind {
    SyncGroup(u8),
    ChannelIsolated,
    TilingActive,
    FilterOverride,
    PixelGridDisabled,
    BackdropActive,
    DualSourceActive,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SolvedViewportChrome {
    pub capsule_rect: Option<Rect>,
    pub action_rects: Vec<(ViewportChromeAction, Rect)>,
    pub badge_strip_rect: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewportChromeSpec {
    pub pane_id: StagePaneId,
    pub hovered: bool,
    pub dragging: bool,
    pub sync_group: Option<u8>,
    pub can_split: bool,
    pub can_close: bool,
    pub badge_corner: ViewportChromeCorner,
    pub non_default_badges: Vec<ViewportStatusBadgeKind>,
}

impl ViewportChromeSpec {
    #[must_use]
    pub fn minimal(pane_id: StagePaneId) -> Self {
        Self {
            pane_id,
            hovered: false,
            dragging: false,
            sync_group: None,
            can_split: true,
            can_close: true,
            badge_corner: ViewportChromeCorner::BottomLeft,
            non_default_badges: Vec::new(),
        }
    }

    #[must_use]
    pub fn from_viewport(spec: &CanvasViewportSpec, sync_group: Option<u8>) -> Self {
        let mut badges = Vec::new();
        if let Some(group) = sync_group {
            badges.push(ViewportStatusBadgeKind::SyncGroup(group));
        }
        if spec.effect.channel_mode != HdrChannelMode::Rgba {
            badges.push(ViewportStatusBadgeKind::ChannelIsolated);
        }
        if spec.effect.tiling != ViewportTilingMode::Off {
            badges.push(ViewportStatusBadgeKind::TilingActive);
        }
        if spec.effect.filter != ViewportFilterMode::Auto {
            badges.push(ViewportStatusBadgeKind::FilterOverride);
        }
        if !spec.effect.pixel_grid_enabled {
            badges.push(ViewportStatusBadgeKind::PixelGridDisabled);
        }
        if spec.effect.backdrop.blur_enabled || spec.effect.backdrop.darken_alpha > 0.0 {
            badges.push(ViewportStatusBadgeKind::BackdropActive);
        }
        if spec.dual_source_active {
            badges.push(ViewportStatusBadgeKind::DualSourceActive);
        }
        Self {
            pane_id: spec.pane_id,
            hovered: false,
            dragging: false,
            sync_group,
            can_split: true,
            can_close: true,
            badge_corner: ViewportChromeCorner::BottomLeft,
            non_default_badges: badges,
        }
    }

    #[inline]
    #[must_use]
    pub const fn capsule_visible(&self) -> bool {
        self.hovered || self.dragging
    }

    #[inline]
    #[must_use]
    pub fn badges_visible(&self) -> bool {
        !self.non_default_badges.is_empty()
    }

    #[must_use]
    pub fn visible_actions(&self) -> Vec<ViewportChromeAction> {
        let mut actions = Vec::with_capacity(4);
        actions.push(ViewportChromeAction::Drag);
        if self.can_split {
            actions.push(ViewportChromeAction::Split);
        }
        actions.push(ViewportChromeAction::ToggleSync);
        if self.can_close {
            actions.push(ViewportChromeAction::Close);
        }
        actions
    }

    #[must_use]
    pub fn solve_layout(&self, pane_rect: Rect) -> SolvedViewportChrome {
        let mut out = SolvedViewportChrome::default();
        if !pane_rect.size.x.is_finite()
            || !pane_rect.size.y.is_finite()
            || pane_rect.size.x <= 0.0
            || pane_rect.size.y <= 0.0
        {
            return out;
        }
        if self.capsule_visible() {
            let actions = self.visible_actions();
            let count = actions.len();
            let raw_w = VIEWPORT_CHROME_CAPSULE_PADDING_X_DP * 2.0
                + VIEWPORT_CHROME_ACTION_BUTTON_SIZE_DP * count as f32
                + VIEWPORT_CHROME_ACTION_GAP_DP * count.saturating_sub(1) as f32;
            let max_w = (pane_rect.size.x - VIEWPORT_CHROME_CAPSULE_TOP_INSET_DP * 2.0).max(0.0);
            let capsule_w = raw_w.min(max_w);
            let capsule_h = VIEWPORT_CHROME_CAPSULE_HEIGHT_DP.min(pane_rect.size.y);
            if capsule_w > 0.0 && capsule_h > 0.0 {
                let x = pane_rect.origin.x + (pane_rect.size.x - capsule_w) * 0.5;
                let y = pane_rect.origin.y + VIEWPORT_CHROME_CAPSULE_TOP_INSET_DP;
                let capsule = Rect::new(x, y, capsule_w, capsule_h);
                out.capsule_rect = Some(capsule);

                let btn_h = VIEWPORT_CHROME_ACTION_BUTTON_SIZE_DP.min(capsule_h);
                let btn_y = capsule.origin.y + (capsule_h - btn_h) * 0.5;
                let inner_w = (capsule_w - VIEWPORT_CHROME_CAPSULE_PADDING_X_DP * 2.0).max(0.0);
                let total_gap = VIEWPORT_CHROME_ACTION_GAP_DP * count.saturating_sub(1) as f32;
                let btn_w = if count > 0 {
                    ((inner_w - total_gap) / count as f32)
                        .clamp(0.0, VIEWPORT_CHROME_ACTION_BUTTON_SIZE_DP)
                } else {
                    0.0
                };
                let mut cursor_x = capsule.origin.x + VIEWPORT_CHROME_CAPSULE_PADDING_X_DP;
                for action in actions {
                    out.action_rects
                        .push((action, Rect::new(cursor_x, btn_y, btn_w, btn_h)));
                    cursor_x += btn_w + VIEWPORT_CHROME_ACTION_GAP_DP;
                }
            }
        }
        if self.badges_visible() {
            let count = self.non_default_badges.len();
            let raw_w = VIEWPORT_CHROME_BADGE_MIN_WIDTH_DP * count as f32
                + VIEWPORT_CHROME_BADGE_GAP_DP * count.saturating_sub(1) as f32;
            let max_w = (pane_rect.size.x - VIEWPORT_CHROME_BADGE_INSET_DP * 2.0).max(0.0);
            let strip_w = raw_w.min(max_w);
            let strip_h = VIEWPORT_CHROME_BADGE_HEIGHT_DP.min(pane_rect.size.y);
            if strip_w > 0.0 && strip_h > 0.0 {
                let x = match self.badge_corner {
                    ViewportChromeCorner::TopLeft | ViewportChromeCorner::BottomLeft => {
                        pane_rect.origin.x + VIEWPORT_CHROME_BADGE_INSET_DP
                    }
                    ViewportChromeCorner::TopRight | ViewportChromeCorner::BottomRight => {
                        pane_rect.origin.x + pane_rect.size.x
                            - VIEWPORT_CHROME_BADGE_INSET_DP
                            - strip_w
                    }
                };
                let y = match self.badge_corner {
                    ViewportChromeCorner::TopLeft | ViewportChromeCorner::TopRight => {
                        pane_rect.origin.y + VIEWPORT_CHROME_BADGE_INSET_DP
                    }
                    ViewportChromeCorner::BottomLeft | ViewportChromeCorner::BottomRight => {
                        pane_rect.origin.y + pane_rect.size.y
                            - VIEWPORT_CHROME_BADGE_INSET_DP
                            - strip_h
                    }
                };
                out.badge_strip_rect = Some(Rect::new(x, y, strip_w, strip_h));
            }
        }
        out
    }

    #[must_use]
    pub fn hit_test_action(&self, pane_rect: Rect, pointer: Vec2) -> Option<ViewportChromeAction> {
        let solved = self.solve_layout(pane_rect);
        solved
            .action_rects
            .into_iter()
            .find(|(_, rect)| rect.contains_point(pointer))
            .map(|(action, _)| action)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewportStage {
    pub layout: StageLayout,
    pub viewports: Vec<CanvasViewportSpec>,
    pub active_pane_id: Option<StagePaneId>,
}

impl ViewportStage {
    #[must_use]
    pub fn single(pane_id: StagePaneId) -> Self {
        Self {
            layout: StageLayout::from_preset(StagePreset::Single, &[pane_id]),
            viewports: vec![CanvasViewportSpec::read_only_single(pane_id)],
            active_pane_id: Some(pane_id),
        }
    }

    pub fn sync_effects_from_active(&mut self) -> bool {
        let Some(active_id) = self.active_pane_id else {
            return false;
        };
        let Some(src_effect) = self
            .viewports
            .iter()
            .find(|v| v.pane_id == active_id)
            .map(|v| v.effect)
        else {
            return false;
        };
        for vp in &mut self.viewports {
            vp.effect = src_effect;
        }
        true
    }
}

#[must_use]
pub fn compute_overview_red_box(
    overview_image_rect: Rect,
    detail_zoom: f32,
    detail_center_norm: Vec2,
    min_side_dp: f32,
) -> Rect {
    let z = if detail_zoom.is_finite() {
        detail_zoom.max(1.0)
    } else {
        1.0
    };
    let min_side = min_side_dp.max(4.0);
    let w = (overview_image_rect.size.x / z)
        .max(min_side)
        .min(overview_image_rect.size.x);
    let h = (overview_image_rect.size.y / z)
        .max(min_side)
        .min(overview_image_rect.size.y);
    let cx_norm = if detail_center_norm.x.is_finite() {
        detail_center_norm.x.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let cy_norm = if detail_center_norm.y.is_finite() {
        detail_center_norm.y.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let raw_x = overview_image_rect.origin.x + cx_norm * overview_image_rect.size.x - w * 0.5;
    let raw_y = overview_image_rect.origin.y + cy_norm * overview_image_rect.size.y - h * 0.5;
    let max_x = overview_image_rect.origin.x + (overview_image_rect.size.x - w).max(0.0);
    let max_y = overview_image_rect.origin.y + (overview_image_rect.size.y - h).max(0.0);
    Rect::new(
        raw_x.clamp(overview_image_rect.origin.x, max_x),
        raw_y.clamp(overview_image_rect.origin.y, max_y),
        w,
        h,
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WipeOverlaySpec {
    pub stage_rect: Rect,
    pub split: f32,
    pub vertical_wipe: bool,
    pub line_thickness_dp: f32,
    pub handle_diameter_dp: f32,
    pub hit_slop_dp: f32,
    pub hovered: bool,
    pub dragging: bool,
    pub z: u16,
}

impl WipeOverlaySpec {
    #[must_use]
    pub const fn new(stage_rect: Rect, split: f32, vertical_wipe: bool) -> Self {
        Self {
            stage_rect,
            split,
            vertical_wipe,
            line_thickness_dp: 2.0,
            handle_diameter_dp: 28.0,
            hit_slop_dp: 12.0,
            hovered: false,
            dragging: false,
            z: WIPE_OVERLAY_DEFAULT_Z,
        }
    }

    #[must_use]
    pub fn solve(&self) -> SolvedWipeOverlay {
        let split = if self.split.is_finite() {
            self.split.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let thickness = self.line_thickness_dp.max(1.0);
        let diameter = self.handle_diameter_dp.max(12.0);
        let slop = self.hit_slop_dp.max(thickness * 0.5);
        let stage = self.stage_rect;

        let (line_rect, handle_rect, hit_rect, split_axis_px) = if self.vertical_wipe {
            let y = stage.origin.y + stage.size.y * split;
            let cx = stage.origin.x + stage.size.x * 0.5;
            let line = Rect::new(stage.origin.x, y - thickness * 0.5, stage.size.x, thickness);
            let handle = Rect::new(cx - diameter * 0.5, y - diameter * 0.5, diameter, diameter);
            let hit = Rect::new(stage.origin.x, y - slop, stage.size.x, slop * 2.0);
            (line, handle, hit, y)
        } else {
            let x = stage.origin.x + stage.size.x * split;
            let cy = stage.origin.y + stage.size.y * 0.5;
            let line = Rect::new(x - thickness * 0.5, stage.origin.y, thickness, stage.size.y);
            let handle = Rect::new(x - diameter * 0.5, cy - diameter * 0.5, diameter, diameter);
            let hit = Rect::new(x - slop, stage.origin.y, slop * 2.0, stage.size.y);
            (line, handle, hit, x)
        };

        SolvedWipeOverlay {
            split,
            split_axis_px,
            line_rect,
            handle_rect,
            hit_rect,
            wipe_clip_rect: [stage.origin.x, stage.origin.y, stage.size.x, stage.size.y],
        }
    }

    #[must_use]
    pub fn split_from_pointer(&self, pointer: Vec2) -> f32 {
        let stage = self.stage_rect;
        if self.vertical_wipe {
            let h = stage.size.y.max(1.0);
            ((pointer.y - stage.origin.y) / h).clamp(0.0, 1.0)
        } else {
            let w = stage.size.x.max(1.0);
            ((pointer.x - stage.origin.x) / w).clamp(0.0, 1.0)
        }
    }

    #[must_use]
    pub fn hit_test(&self, pointer: Vec2) -> bool {
        let solved = self.solve();
        solved.hit_rect.contains_point(pointer) || solved.handle_rect.contains_point(pointer)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolvedWipeOverlay {
    pub split: f32,
    pub split_axis_px: f32,
    pub line_rect: Rect,
    pub handle_rect: Rect,
    pub hit_rect: Rect,
    pub wipe_clip_rect: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WipeDragStep {
    pub split: f32,
    pub dirty: DirtyFlags,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WipeDragController {
    pub split: f32,
    pub vertical_wipe: bool,
    pub hovered: bool,
    pub dragging: bool,
}

impl Default for WipeDragController {
    fn default() -> Self {
        Self::new(0.5, false)
    }
}

impl WipeDragController {
    #[must_use]
    pub fn new(split: f32, vertical_wipe: bool) -> Self {
        Self {
            split: if split.is_finite() {
                split.clamp(0.0, 1.0)
            } else {
                0.5
            },
            vertical_wipe,
            hovered: false,
            dragging: false,
        }
    }

    #[must_use]
    pub const fn overlay_spec(&self, stage_rect: Rect) -> WipeOverlaySpec {
        let mut spec = WipeOverlaySpec::new(stage_rect, self.split, self.vertical_wipe);
        spec.hovered = self.hovered;
        spec.dragging = self.dragging;
        spec
    }

    pub fn on_pointer_down(&mut self, stage_rect: Rect, pointer: Vec2) -> WipeDragStep {
        let spec = self.overlay_spec(stage_rect);
        if !spec.hit_test(pointer) {
            return WipeDragStep {
                split: self.split,
                dirty: DirtyFlags::from_bits_truncate(0),
            };
        }
        self.dragging = true;
        self.hovered = true;
        self.split = spec.split_from_pointer(pointer);
        WipeDragStep {
            split: self.split,
            dirty: DirtyFlags::PAINT,
        }
    }

    pub fn on_pointer_move(&mut self, stage_rect: Rect, pointer: Vec2) -> WipeDragStep {
        let spec = self.overlay_spec(stage_rect);
        if self.dragging {
            let next = spec.split_from_pointer(pointer);
            let dirty = if (next - self.split).abs() > 1e-5 {
                self.split = next;
                DirtyFlags::PAINT
            } else {
                DirtyFlags::from_bits_truncate(0)
            };
            return WipeDragStep {
                split: self.split,
                dirty,
            };
        }
        let next_hover = spec.hit_test(pointer);
        let dirty = if next_hover != self.hovered {
            self.hovered = next_hover;
            DirtyFlags::PAINT
        } else {
            DirtyFlags::from_bits_truncate(0)
        };
        WipeDragStep {
            split: self.split,
            dirty,
        }
    }

    pub fn on_pointer_up(&mut self) -> WipeDragStep {
        if !self.dragging {
            return WipeDragStep {
                split: self.split,
                dirty: DirtyFlags::from_bits_truncate(0),
            };
        }
        self.dragging = false;
        WipeDragStep {
            split: self.split,
            dirty: DirtyFlags::PAINT,
        }
    }

    pub fn on_double_click(&mut self) -> WipeDragStep {
        let dirty = if (self.split - 0.5).abs() > 1e-5 {
            self.split = 0.5;
            DirtyFlags::PAINT
        } else {
            DirtyFlags::from_bits_truncate(0)
        };
        WipeDragStep {
            split: self.split,
            dirty,
        }
    }
}

#[must_use]
pub fn paint_wipe_overlay(node: u64, desc: &WipeOverlaySpec) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    if !desc.stage_rect.size.x.is_finite()
        || !desc.stage_rect.size.y.is_finite()
        || desc.stage_rect.size.x <= 0.0
        || desc.stage_rect.size.y <= 0.0
    {
        return out;
    }

    let solved = desc.solve();
    let line_token = if desc.dragging {
        Token::ACCENT
    } else if desc.hovered {
        Token::TEXT_PRIMARY
    } else {
        Token::CARD_BORDER
    };
    let handle_fill = if desc.dragging {
        Token::ACCENT
    } else if desc.hovered {
        Token::SURFACE_RAISED
    } else {
        Token::SURFACE
    };
    let handle_border = if desc.dragging {
        Token::PRESSED
    } else {
        Token::CARD_BORDER
    };
    let grip_token = if desc.dragging {
        Token::ON_ACCENT
    } else {
        Token::TEXT_SECONDARY
    };

    out.primitives.push(instance(
        solved.line_rect,
        [0.0; 4],
        line_token,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        desc.z,
    ));

    let half_r = solved.handle_rect.size.x.min(solved.handle_rect.size.y) * 0.5;
    out.primitives.push(outlined_exempt(
        solved.handle_rect,
        half_r,
        handle_fill,
        handle_border,
        1.5,
        4.0,
        desc.z.saturating_add(1),
    ));

    let center = solved.handle_rect.center();
    let bar_len = (solved.handle_rect.size.x * 0.32).max(6.0);
    let bar_thick = 1.5;
    let offset = 2.5;
    for sign in [-1.0_f32, 1.0_f32] {
        let grip_rect = if desc.vertical_wipe {
            Rect::new(
                center.x - bar_len * 0.5,
                center.y + sign * offset - bar_thick * 0.5,
                bar_len,
                bar_thick,
            )
        } else {
            Rect::new(
                center.x + sign * offset - bar_thick * 0.5,
                center.y - bar_len * 0.5,
                bar_thick,
                bar_len,
            )
        };
        out.primitives.push(instance(
            grip_rect,
            [bar_thick * 0.5; 4],
            grip_token,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Content,
            desc.z.saturating_add(2),
        ));
    }

    let cursor = splitter_cursor(if desc.vertical_wipe {
        ScrollAxis::Vertical
    } else {
        ScrollAxis::Horizontal
    });
    out.hit = Some(
        HitRegion::new(
            node,
            UI_LAYER,
            u32::from(desc.z.saturating_add(2)),
            solved.hit_rect,
        )
        .with_cursor(cursor),
    );

    out
}

#[cfg(test)]
mod tests {
    use unbound_input::CursorKind;

    use super::*;

    fn assert_non_overlapping_inside(solved: &SolvedStageLayout, bounds: Rect) {
        for pane in &solved.panes {
            assert!(pane.rect.origin.x >= bounds.origin.x - 1e-3);
            assert!(pane.rect.origin.y >= bounds.origin.y - 1e-3);
            assert!(pane.rect.origin.x + pane.rect.size.x <= bounds.origin.x + bounds.size.x + 1e-3);
            assert!(pane.rect.origin.y + pane.rect.size.y <= bounds.origin.y + bounds.size.y + 1e-3);
            assert!(pane.rect.size.x > 0.0 && pane.rect.size.y > 0.0);
        }
        for i in 0..solved.panes.len() {
            for j in (i + 1)..solved.panes.len() {
                let a = solved.panes[i].rect;
                let b = solved.panes[j].rect;
                let ox = (a.origin.x + a.size.x).min(b.origin.x + b.size.x)
                    - a.origin.x.max(b.origin.x);
                let oy = (a.origin.y + a.size.y).min(b.origin.y + b.size.y)
                    - a.origin.y.max(b.origin.y);
                assert!(
                    ox <= STAGE_SIBLING_OVERLAP_TOLERANCE_PX
                        || oy <= STAGE_SIBLING_OVERLAP_TOLERANCE_PX,
                    "panes {i} and {j} overlap: ox={ox}, oy={oy}"
                );
            }
        }
    }

    #[test]
    fn n_ary_presets_cover_3_6_9_and_main_side_without_overlap() {
        let bounds = Rect::new(0.0, 0.0, 1200.0, 900.0);
        let ids: Vec<StagePaneId> = (1..=16).map(StagePaneId).collect();

        let l1x3 = StageLayout::grid_1x3(&ids[..3]);
        assert_eq!(l1x3.pane_count(), 3);
        let s1x3 = l1x3.solve(bounds, 6.0);
        assert_eq!(s1x3.panes.len(), 3);
        assert_eq!(s1x3.dividers.len(), 2);
        assert_non_overlapping_inside(&s1x3, bounds);

        let l2x3 = StageLayout::grid_2x3(&ids[..6]);
        assert_eq!(l2x3.pane_count(), 6);
        let s2x3 = l2x3.solve(bounds, 4.0);
        assert_eq!(s2x3.panes.len(), 6);
        assert_non_overlapping_inside(&s2x3, bounds);

        let l3x3 = StageLayout::grid_3x3(&ids[..9]);
        assert_eq!(l3x3.pane_count(), 9);
        let s3x3 = l3x3.solve(bounds, 4.0);
        assert_eq!(s3x3.panes.len(), 9);
        assert_non_overlapping_inside(&s3x3, bounds);

        let l_side = StageLayout::main_with_side_stack(&ids[..4], 0.65);
        assert_eq!(l_side.pane_count(), 4);
        let s_side = l_side.solve(bounds, 4.0);
        assert_eq!(s_side.panes.len(), 4);
        assert!(s_side.panes[0].rect.size.x > s_side.panes[1].rect.size.x);
        assert_non_overlapping_inside(&s_side, bounds);
    }

    #[test]
    fn divider_drag_conserves_adjacent_weight_sum_clamps_min_size_and_double_click_resets_locally() {
        let bounds = Rect::new(0.0, 0.0, 900.0, 600.0);
        let mut layout = StageLayout::grid_1x3(&[StagePaneId(1), StagePaneId(2), StagePaneId(3)]);
        let div0 = DividerPath::new(Vec::new(), 0);

        let before = layout.solve(bounds, 0.0);
        let third_w_before = before.panes[2].rect.size.x;
        let pair_w_before = before.panes[0].rect.size.x + before.panes[1].rect.size.x;

        assert!(layout.drag_divider(&div0, 100.0, bounds, 0.0));
        let after = layout.solve(bounds, 0.0);
        assert!((after.panes[2].rect.size.x - third_w_before).abs() < 1e-3);
        assert!((after.panes[0].rect.size.x + after.panes[1].rect.size.x - pair_w_before).abs() < 1e-3);
        assert!((after.panes[0].rect.size.x - 400.0).abs() < 1e-2);
        assert!((after.panes[1].rect.size.x - 200.0).abs() < 1e-2);

        let _ = layout.drag_divider(&div0, 500.0, bounds, 0.0);
        let clamped = layout.solve(bounds, 0.0);
        assert!(clamped.panes[1].rect.size.x >= STAGE_MIN_PANE_WIDTH_DP - 1e-2);
        assert!((clamped.panes[2].rect.size.x - third_w_before).abs() < 1e-3);

        assert!(layout.reset_divider_even(&div0));
        let reset = layout.solve(bounds, 0.0);
        assert!((reset.panes[0].rect.size.x - reset.panes[1].rect.size.x).abs() < 1e-2);
        assert!((reset.panes[2].rect.size.x - third_w_before).abs() < 1e-3);
    }

    #[test]
    fn dynamic_split_and_remove_respect_bounds_capacity_and_stable_keys() {
        let small = Rect::new(0.0, 0.0, 420.0, 300.0);
        let mut layout = StageLayout::single(StagePaneId(10));
        assert_eq!(layout.max_panes_for_bounds(small, 4.0), 9);
        assert!(layout.split_pane(
            StagePaneId(10),
            StageAxis::ColsFirst,
            StagePaneId(20),
            small,
            4.0,
        ));
        assert_eq!(layout.pane_ids(), vec![StagePaneId(10), StagePaneId(20)]);

        assert!(!layout.split_pane(
            StagePaneId(10),
            StageAxis::ColsFirst,
            StagePaneId(30),
            small,
            4.0,
        ));
        assert!(layout.split_pane(
            StagePaneId(10),
            StageAxis::RowsFirst,
            StagePaneId(30),
            small,
            4.0,
        ));
        assert_eq!(
            layout.pane_ids(),
            vec![StagePaneId(10), StagePaneId(30), StagePaneId(20)]
        );

        assert!(layout.remove_pane(StagePaneId(30)));
        assert_eq!(layout.pane_ids(), vec![StagePaneId(10), StagePaneId(20)]);
    }

    #[test]
    fn max_panes_64_configurable_cap_and_120x90_min_size() {
        assert_eq!(MAX_STAGE_PANES, 64);
        assert!((STAGE_MIN_PANE_WIDTH_DP - 120.0).abs() < 1e-4);
        assert!((STAGE_MIN_PANE_HEIGHT_DP - 90.0).abs() < 1e-4);

        let large = Rect::new(0.0, 0.0, 1280.0, 960.0);
        let ids: Vec<StagePaneId> = (1..=64).map(StagePaneId).collect();
        let root = SplitNode::grid(8, 8, &ids).expect("8x8 grid should build 64 panes");
        assert_eq!(root.pane_count(), 64);

        let mut layout = StageLayout {
            preset: StagePreset::Grid3x3,
            root: Some(root),
            min_pane_size: Vec2::new(STAGE_MIN_PANE_WIDTH_DP, STAGE_MIN_PANE_HEIGHT_DP),
            weights_dirty: false,
            max_panes: MAX_STAGE_PANES,
        };
        assert_eq!(layout.max_panes_for_bounds(large, 4.0), 64);
        let solved = layout.solve(large, 4.0);
        assert_eq!(solved.panes.len(), 64);
        assert_non_overlapping_inside(&solved, large);
        assert!(!layout.can_split_pane(StagePaneId(1), StageAxis::ColsFirst, large, 4.0));

        layout = layout.with_max_panes(16);
        assert_eq!(layout.max_panes_for_bounds(large, 4.0), 16);
        let clamped_min = layout.with_max_panes(0);
        assert_eq!(clamped_min.max_panes, 1);
    }

    #[test]
    fn normalize_flattens_same_axis_nested_splits_collapses_single_and_normalizes_weights() {
        let mut tree = SplitNode::Split {
            axis: StageAxis::ColsFirst,
            children: vec![
                SplitChild::leaf(0.4, StagePaneId(1)),
                SplitChild::subtree(
                    0.6,
                    SplitNode::Split {
                        axis: StageAxis::ColsFirst,
                        children: vec![
                            SplitChild::leaf(0.25, StagePaneId(2)),
                            SplitChild::subtree(
                                0.75,
                                SplitNode::Split {
                                    axis: StageAxis::ColsFirst,
                                    children: vec![
                                        SplitChild::leaf(1.0, StagePaneId(3)),
                                        SplitChild::subtree(
                                            1.0,
                                            SplitNode::Split {
                                                axis: StageAxis::RowsFirst,
                                                children: vec![SplitChild::leaf(1.0, StagePaneId(4))],
                                            },
                                        ),
                                    ],
                                },
                            ),
                        ],
                    },
                ),
            ],
        };

        tree.normalize();

        match &tree {
            SplitNode::Split { axis, children } => {
                assert_eq!(*axis, StageAxis::ColsFirst);
                assert_eq!(children.len(), 4);
                assert_eq!(children[0].node, SplitNode::Leaf(StagePaneId(1)));
                assert_eq!(children[1].node, SplitNode::Leaf(StagePaneId(2)));
                assert_eq!(children[2].node, SplitNode::Leaf(StagePaneId(3)));
                assert_eq!(children[3].node, SplitNode::Leaf(StagePaneId(4)));
                assert!((children[0].weight - 0.4).abs() < 1e-4);
                assert!((children[1].weight - 0.15).abs() < 1e-4);
                assert!((children[2].weight - 0.225).abs() < 1e-4);
                assert!((children[3].weight - 0.225).abs() < 1e-4);
                let sum: f32 = children.iter().map(|c| c.weight).sum();
                assert!((sum - 1.0).abs() < 1e-4);
            }
            SplitNode::Leaf(_) => panic!("expected flattened split node"),
        }

        let mut single_wrapped = SplitNode::Split {
            axis: StageAxis::RowsFirst,
            children: vec![SplitChild::leaf(f32::NAN, StagePaneId(7))],
        };
        single_wrapped.normalize();
        assert_eq!(single_wrapped, SplitNode::Leaf(StagePaneId(7)));
    }

    #[test]
    fn five_drop_zone_hit_test_and_preview_motion_contract() {
        let pane = Rect::new(100.0, 50.0, 400.0, 200.0);

        assert_eq!(hit_test_drop_zone(pane, Vec2::new(50.0, 150.0), false), None);
        assert_eq!(
            hit_test_drop_zone(pane, Vec2::new(140.0, 150.0), false),
            Some(StageDropZone::Left)
        );
        assert_eq!(
            hit_test_drop_zone(pane, Vec2::new(460.0, 150.0), false),
            Some(StageDropZone::Right)
        );
        assert_eq!(
            hit_test_drop_zone(pane, Vec2::new(300.0, 70.0), false),
            Some(StageDropZone::Top)
        );
        assert_eq!(
            hit_test_drop_zone(pane, Vec2::new(300.0, 230.0), false),
            Some(StageDropZone::Bottom)
        );
        assert_eq!(
            hit_test_drop_zone(pane, Vec2::new(300.0, 150.0), false),
            Some(StageDropZone::CenterSwap)
        );
        assert_eq!(
            hit_test_drop_zone(pane, Vec2::new(300.0, 150.0), true),
            Some(StageDropZone::CenterReplace)
        );

        let left_spec = compute_drop_preview_spec(pane, StageDropZone::Left);
        assert!(!left_spec.is_nest);
        assert_eq!(left_spec.rect, Rect::new(100.0, 50.0, 200.0, 200.0));

        let right_spec = compute_drop_preview_spec(pane, StageDropZone::Right);
        assert!(!right_spec.is_nest);
        assert_eq!(right_spec.rect, Rect::new(300.0, 50.0, 200.0, 200.0));

        let top_spec = compute_drop_preview_spec(pane, StageDropZone::Top);
        assert!(!top_spec.is_nest);
        assert_eq!(top_spec.rect, Rect::new(100.0, 50.0, 400.0, 100.0));

        let bottom_spec = compute_drop_preview_spec(pane, StageDropZone::Bottom);
        assert!(!bottom_spec.is_nest);
        assert_eq!(bottom_spec.rect, Rect::new(100.0, 150.0, 400.0, 100.0));

        let swap_spec = compute_drop_preview_spec(pane, StageDropZone::CenterSwap);
        assert!(swap_spec.is_nest);
        assert_eq!(swap_spec.rect, pane);

        let replace_spec = compute_drop_preview_spec(pane, StageDropZone::CenterReplace);
        assert!(replace_spec.is_nest);
        assert_eq!(replace_spec.rect, pane);
    }

    #[test]
    fn stage_layout_swap_replace_and_move_preserve_stable_ids_and_zero_overlap() {
        let bounds = Rect::new(0.0, 0.0, 960.0, 600.0);
        let mut layout = StageLayout::grid_1x3(&[StagePaneId(1), StagePaneId(2), StagePaneId(3)]);

        assert!(layout.swap_panes(StagePaneId(1), StagePaneId(3)));
        assert_eq!(
            layout.pane_ids(),
            vec![StagePaneId(3), StagePaneId(2), StagePaneId(1)]
        );
        assert_non_overlapping_inside(&layout.solve(bounds, 4.0), bounds);

        assert!(layout.move_pane_to_zone(
            StagePaneId(1),
            StagePaneId(3),
            StageDropZone::Top,
            bounds,
            4.0,
        ));
        assert_eq!(
            layout.pane_ids(),
            vec![StagePaneId(1), StagePaneId(3), StagePaneId(2)]
        );
        assert_non_overlapping_inside(&layout.solve(bounds, 4.0), bounds);

        assert!(layout.move_pane_to_zone(
            StagePaneId(1),
            StagePaneId(2),
            StageDropZone::CenterReplace,
            bounds,
            4.0,
        ));
        assert_eq!(layout.pane_ids(), vec![StagePaneId(3), StagePaneId(1)]);
        assert_non_overlapping_inside(&layout.solve(bounds, 4.0), bounds);

        assert!(layout.replace_pane(StagePaneId(1), StagePaneId(99)));
        assert_eq!(layout.pane_ids(), vec![StagePaneId(3), StagePaneId(99)]);

        assert!(layout.insert_pane_at_zone(
            StagePaneId(3),
            StagePaneId(42),
            StageDropZone::Left,
            bounds,
            4.0,
        ));
        assert_eq!(
            layout.pane_ids(),
            vec![StagePaneId(42), StagePaneId(3), StagePaneId(99)]
        );
        assert_non_overlapping_inside(&layout.solve(bounds, 4.0), bounds);
    }

    #[test]
    fn stage_layout_preset_round_trips_and_chrome_spec_stays_minimal() {
        let layout = StageLayout::grid_2x2(&[
            StagePaneId(1),
            StagePaneId(2),
            StagePaneId(3),
            StagePaneId(4),
        ])
        .with_max_panes(32);
        let preset = StageLayoutPreset::from_layout("2x2 Compare", &layout);
        fn assert_serde<T: Serialize + for<'de> Deserialize<'de>>(_: &T) {}
        assert_serde(&preset);
        assert_serde(&ViewportChromeSpec::minimal(StagePaneId(1)));
        assert_eq!(preset.name, "2x2 Compare");
        assert_eq!(preset.pane_count(), 4);
        assert_eq!(preset.to_layout().max_panes, 32);
        assert_eq!(preset.clone().into_layout(), layout);

        let pane_rect = Rect::new(20.0, 30.0, 360.0, 240.0);
        let default_vp = CanvasViewportSpec::read_only_single(StagePaneId(1));
        let mut chrome = ViewportChromeSpec::from_viewport(&default_vp, None);
        assert!(!chrome.capsule_visible());
        assert!(!chrome.badges_visible());
        let idle = chrome.solve_layout(pane_rect);
        assert!(idle.capsule_rect.is_none());
        assert!(idle.action_rects.is_empty());
        assert!(idle.badge_strip_rect.is_none());

        chrome.hovered = true;
        let hovered = chrome.solve_layout(pane_rect);
        let capsule = hovered.capsule_rect.expect("capsule should show on hover");
        assert!(capsule.size.x < pane_rect.size.x * 0.5);
        assert_eq!(hovered.action_rects.len(), 4);
        let first_center = hovered.action_rects[0].1.center();
        assert_eq!(
            chrome.hit_test_action(pane_rect, first_center),
            Some(ViewportChromeAction::Drag)
        );

        let mut custom_vp = default_vp;
        custom_vp.effect.channel_mode = HdrChannelMode::Red;
        custom_vp.effect.tiling = ViewportTilingMode::Both;
        let badged = ViewportChromeSpec::from_viewport(&custom_vp, Some(1));
        assert!(!badged.capsule_visible());
        assert!(badged.badges_visible());
        assert_eq!(badged.non_default_badges.len(), 3);
        let solved_badged = badged.solve_layout(pane_rect);
        assert!(solved_badged.capsule_rect.is_none());
        assert!(solved_badged.badge_strip_rect.is_some());
    }

    #[test]
    fn legacy_divider_target_and_grid_2x2_remain_compatible() {
        let mut layout = StageLayout::from_preset(
            StagePreset::Grid2x2,
            &[StagePaneId(1), StagePaneId(2), StagePaneId(3), StagePaneId(4)],
        );
        layout.set_divider_ratio(DividerTarget::PrimaryBand { band_index: 0 }, 0.3);
        let bands = layout.to_legacy_bands();
        assert_eq!(bands.len(), 2);
        assert!((bands[0].weight - 0.3).abs() < 1e-4);
        assert!((bands[1].weight - 0.7).abs() < 1e-4);
        layout.reset_weights();
        assert!(!layout.weights_dirty);
        let reset_bands = layout.to_legacy_bands();
        assert!((reset_bands[0].weight - 0.5).abs() < 1e-4);
    }

    #[test]
    fn interaction_policy_and_effect_sync_contract() {
        assert!(InteractionPolicy::ReadOnlyInspect.left_drag_pans_viewport());
        assert!(!InteractionPolicy::ReadOnlyInspect.allows_element_transform());
        assert!(!InteractionPolicy::EditableBoard.left_drag_pans_viewport());
        assert!(InteractionPolicy::EditableBoard.allows_element_transform());

        let mut stage = ViewportStage::single(StagePaneId(1));
        let mut second = CanvasViewportSpec::read_only_single(StagePaneId(2));
        second.effect.pixel_grid_enabled = false;
        stage.viewports.push(second);
        stage.viewports[0].effect.channel_mode = HdrChannelMode::Red;
        assert!(stage.sync_effects_from_active());
        assert_eq!(stage.viewports[1].effect.channel_mode, HdrChannelMode::Red);
        assert!(stage.viewports[1].effect.pixel_grid_enabled);
    }

    #[test]
    fn overview_red_box_clamps_inside_overview_rect() {
        let ov = Rect::new(10.0, 20.0, 200.0, 100.0);
        let rb = compute_overview_red_box(ov, 4.0, Vec2::new(1.0, 1.0), 12.0);
        assert!((rb.size.x - 50.0).abs() < 1e-4);
        assert!((rb.size.y - 25.0).abs() < 1e-4);
        assert!((rb.origin.x + rb.size.x - 210.0).abs() < 1e-4);
        assert!((rb.origin.y + rb.size.y - 120.0).abs() < 1e-4);
    }

    #[test]
    fn wipe_overlay_and_drag_controller_are_strictly_paint_only_zero_reflow() {
        let stage = Rect::new(240.0, 80.0, 800.0, 600.0);
        let mut ctrl = WipeDragController::new(0.5, false);

        let down = ctrl.on_pointer_down(stage, Vec2::new(640.0, 380.0));
        assert!(ctrl.dragging);
        assert_eq!(down.dirty, DirtyFlags::PAINT);
        assert!(!down.dirty.contains(DirtyFlags::LAYOUT));

        let mv = ctrl.on_pointer_move(stage, Vec2::new(840.0, 380.0));
        assert!((mv.split - 0.75).abs() < 1e-4);
        assert_eq!(mv.dirty, DirtyFlags::PAINT);
        assert!(!mv.dirty.contains(DirtyFlags::LAYOUT));

        let spec = ctrl.overlay_spec(stage);
        let solved = spec.solve();
        assert_eq!(solved.wipe_clip_rect, [240.0, 80.0, 800.0, 600.0]);
        assert!((solved.split_axis_px - 840.0).abs() < 1e-3);
        let out = paint_wipe_overlay(42, &spec);
        assert_eq!(out.primitives.len(), 4);
        let hit = out.hit.expect("wipe overlay should emit hit region");
        assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));

        let up = ctrl.on_pointer_up();
        assert!(!ctrl.dragging);
        assert_eq!(up.dirty, DirtyFlags::PAINT);
        let dbl = ctrl.on_double_click();
        assert!((dbl.split - 0.5).abs() < 1e-4);
        assert_eq!(dbl.dirty, DirtyFlags::PAINT);
    }
}
