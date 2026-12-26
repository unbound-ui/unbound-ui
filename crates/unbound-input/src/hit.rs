#![forbid(unsafe_op_in_unsafe_fn)]

use smallvec::SmallVec;
use unbound_math::{
    Affine2, CORNER_N_ROUND, Rect, Vec2, canonicalize_corner_n, sd_superellipse_box,
};
use unbound_vector::{QuadSegment, hit_quad};

use unbound_abi::{DEVTOOLS_Z_BASE, LayerTier};

use crate::cursor::CursorKind;

#[repr(u8)]
#[derive(
    Copy,
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum HitLayer {
    Canvas = 0,
    #[default]
    Flow = 1,
    PageChrome = 2,
    ImmersiveStage = 3,
    GlobalIsland = 4,
    TransientPopup = 5,
    GlobalNotice = 6,
    ModalStack = 7,
    TopMost = 8,
    Debug = 255,
}

impl HitLayer {
    #[inline]
    #[must_use]
    pub const fn from_tier(tier: LayerTier) -> Self {
        match tier {
            LayerTier::Flow => Self::Flow,
            LayerTier::PageChrome => Self::PageChrome,
            LayerTier::ImmersiveStage => Self::ImmersiveStage,
            LayerTier::GlobalIsland => Self::GlobalIsland,
            LayerTier::TransientPopup => Self::TransientPopup,
            LayerTier::GlobalNotice => Self::GlobalNotice,
            LayerTier::ModalStack => Self::ModalStack,
            LayerTier::TopMost => Self::TopMost,
        }
    }

    #[inline]
    #[must_use]
    pub const fn from_z(z: u16) -> Self {
        if z >= DEVTOOLS_Z_BASE {
            Self::Debug
        } else {
            Self::from_tier(LayerTier::classify(z))
        }
    }

    #[inline]
    #[must_use]
    pub const fn to_tier(self) -> Option<LayerTier> {
        match self {
            Self::Canvas | Self::Debug => None,
            Self::Flow => Some(LayerTier::Flow),
            Self::PageChrome => Some(LayerTier::PageChrome),
            Self::ImmersiveStage => Some(LayerTier::ImmersiveStage),
            Self::GlobalIsland => Some(LayerTier::GlobalIsland),
            Self::TransientPopup => Some(LayerTier::TransientPopup),
            Self::GlobalNotice => Some(LayerTier::GlobalNotice),
            Self::ModalStack => Some(LayerTier::ModalStack),
            Self::TopMost => Some(LayerTier::TopMost),
        }
    }

    #[inline]
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    #[must_use]
    pub const fn is_above_flow(self) -> bool {
        (self as u8) > (Self::Flow as u8)
    }

    #[inline]
    #[must_use]
    pub const fn is_portal_blocking(self) -> bool {
        matches!(
            self,
            Self::ImmersiveStage
                | Self::GlobalIsland
                | Self::TransientPopup
                | Self::GlobalNotice
                | Self::ModalStack
                | Self::TopMost
        )
    }

    #[inline]
    #[must_use]
    pub const fn is_debug(self) -> bool {
        matches!(self, Self::Debug)
    }
}

pub const UI_LAYER: HitLayer = HitLayer::Flow;

pub const DEBUG_LAYER: HitLayer = HitLayer::Debug;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ClipRect {
    pub rect: Rect,
    pub radii: [f32; 4],
    pub corner_n: f32,
}

impl ClipRect {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            radii: [0.0; 4],
            corner_n: CORNER_N_ROUND,
        }
    }

    #[must_use]
    pub fn rounded(rect: Rect, radius: f32) -> Self {
        Self {
            rect,
            radii: [radius; 4],
            corner_n: CORNER_N_ROUND,
        }
    }

    #[must_use]
    pub fn with_corner_n(mut self, corner_n: f32) -> Self {
        self.corner_n = canonicalize_corner_n(corner_n);
        self
    }

    #[must_use]
    pub fn contains(&self, point: Vec2) -> bool {
        if !point.is_finite() || !self.rect.is_finite() || self.rect.is_empty() {
            return false;
        }
        if !self.rect.contains_point(point) {
            return false;
        }
        if self.radii.iter().any(|r| !r.is_finite()) {
            return false;
        }
        if self.radii.iter().all(|r| *r <= 0.0) {
            return true;
        }
        superellipse_rect_sdf(self.rect, self.radii, self.corner_n, point) <= 0.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect,
    Rounded {
        radii: [f32; 4],
        corner_n: f32,
    },
    Obb {
        local_rect: Rect,
        transform: Affine2,
    },
    Polygon(Vec<Vec2>),
    Bezier {
        quad: QuadSegment,
        half_width: f32,
    },
}

impl Shape {
    #[must_use]
    pub const fn rounded(radii: [f32; 4]) -> Self {
        Self::Rounded {
            radii,
            corner_n: CORNER_N_ROUND,
        }
    }

    #[must_use]
    pub fn superellipse(radii: [f32; 4], corner_n: f32) -> Self {
        Self::Rounded {
            radii,
            corner_n: canonicalize_corner_n(corner_n),
        }
    }

    #[must_use]
    pub const fn obb(local_rect: Rect, transform: Affine2) -> Self {
        Self::Obb {
            local_rect,
            transform,
        }
    }

    #[must_use]
    pub fn rotated_rect(local_rect: Rect, rotation: f32) -> Self {
        let angle = if rotation.is_finite() { rotation } else { 0.0 };
        Self::Obb {
            local_rect,
            transform: Affine2::around(local_rect.center(), Vec2::ONE, angle, Vec2::ZERO),
        }
    }

    #[must_use]
    pub fn obb_from_center(center: Vec2, half_extents: Vec2, rotation: f32) -> Self {
        let local_rect = Rect::new(
            center.x - half_extents.x,
            center.y - half_extents.y,
            half_extents.x * 2.0,
            half_extents.y * 2.0,
        );
        Self::rotated_rect(local_rect, rotation)
    }

    #[must_use]
    pub fn contains(&self, bounds: Rect, point: Vec2) -> bool {
        if !point.is_finite() || !bounds.is_finite() {
            return false;
        }
        match self {
            Self::Rect => !bounds.is_empty() && bounds.contains_point(point),
            Self::Rounded { radii, corner_n } => {
                superellipse_rect_sdf(bounds, *radii, *corner_n, point) <= 0.0
            }
            Self::Obb {
                local_rect,
                transform,
            } => point_in_obb(*local_rect, *transform, point),
            Self::Polygon(points) => point_in_polygon(points, point),
            Self::Bezier { quad, half_width } => {
                bounds.size.x >= 0.0
                    && bounds.size.y >= 0.0
                    && half_width.is_finite()
                    && *half_width > 0.0
                    && quad.p0.is_finite()
                    && quad.p1.is_finite()
                    && quad.p2.is_finite()
                    && bounds.inflate(*half_width).contains_point(point)
                    && hit_quad(quad, point, *half_width)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HitPolicyFlags(u8);

impl HitPolicyFlags {
    pub const NONE: Self = Self(0);
    pub const CONSUME_WHEEL: Self = Self(1 << 0);
    pub const SUPPRESS_MIDDLE_AUTO_SCROLL: Self = Self(1 << 1);
    pub const PRE_DISPATCH_WHEEL: Self = Self(1 << 2);

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn with(self, other: Self, enabled: bool) -> Self {
        if enabled {
            Self(self.0 | other.0)
        } else {
            Self(self.0 & !other.0)
        }
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HitRegion {
    pub node: u64,
    pub layer: HitLayer,
    pub z: u32,
    pub order: u32,
    pub bounds: Rect,
    pub shape: Shape,
    pub clip: Option<ClipRect>,
    pub receive_events: bool,
    pub cursor: Option<CursorKind>,
    pub receive_ancestor_hover: bool,
    pub block_ancestor_hover: bool,
    pub exploded_layer: u16,
    pub policy: HitPolicyFlags,
}

impl HitRegion {
    #[must_use]
    pub fn new(node: u64, layer: HitLayer, z: u32, bounds: Rect) -> Self {
        Self {
            node,
            layer,
            z,
            order: 0,
            bounds,
            shape: Shape::Rect,
            clip: None,
            receive_events: true,
            cursor: None,
            receive_ancestor_hover: false,
            block_ancestor_hover: false,
            exploded_layer: 0,
            policy: HitPolicyFlags::NONE,
        }
    }

    #[must_use]
    pub fn ui(node: u64, z: u32, bounds: Rect) -> Self {
        Self::new(node, UI_LAYER, z, bounds)
    }

    #[must_use]
    pub fn with_order(mut self, order: u32) -> Self {
        self.order = order;
        self
    }

    #[must_use]
    pub fn with_cursor(mut self, cursor: CursorKind) -> Self {
        self.cursor = Some(cursor);
        self
    }

    #[must_use]
    pub fn with_shape(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }

    #[must_use]
    pub fn with_obb(mut self, local_rect: Rect, transform: Affine2) -> Self {
        self.bounds = transform.transform_rect_bounds(&local_rect);
        self.shape = Shape::Obb {
            local_rect,
            transform,
        };
        self
    }

    #[must_use]
    pub fn with_rotated_rect(self, local_rect: Rect, rotation: f32) -> Self {
        let angle = if rotation.is_finite() { rotation } else { 0.0 };
        let transform = Affine2::around(local_rect.center(), Vec2::ONE, angle, Vec2::ZERO);
        self.with_obb(local_rect, transform)
    }

    #[must_use]
    pub fn with_clip(mut self, clip: ClipRect) -> Self {
        self.clip = Some(clip);
        self
    }

    #[must_use]
    pub fn pass_through(mut self) -> Self {
        self.receive_events = false;
        self
    }

    #[must_use]
    pub fn with_ancestor_hover(mut self, enabled: bool) -> Self {
        self.receive_ancestor_hover = enabled;
        self
    }

    #[must_use]
    pub fn with_block_ancestor_hover(mut self, blocked: bool) -> Self {
        self.block_ancestor_hover = blocked;
        self
    }

    #[must_use]
    pub fn with_exploded_layer(mut self, layer: u16) -> Self {
        self.exploded_layer = layer;
        self
    }

    #[must_use]
    pub const fn with_policy(mut self, policy: HitPolicyFlags) -> Self {
        self.policy = policy;
        self
    }

    #[must_use]
    pub const fn with_consume_wheel(mut self, enabled: bool) -> Self {
        self.policy = self.policy.with(HitPolicyFlags::CONSUME_WHEEL, enabled);
        self
    }

    #[must_use]
    pub const fn with_suppress_middle_auto_scroll(mut self, enabled: bool) -> Self {
        self.policy = self
            .policy
            .with(HitPolicyFlags::SUPPRESS_MIDDLE_AUTO_SCROLL, enabled);
        self
    }

    #[must_use]
    pub const fn with_pre_dispatch_wheel(mut self, enabled: bool) -> Self {
        self.policy = self
            .policy
            .with(HitPolicyFlags::PRE_DISPATCH_WHEEL, enabled);
        self
    }

    #[must_use]
    pub const fn consumes_wheel(&self) -> bool {
        self.policy.contains(HitPolicyFlags::CONSUME_WHEEL)
    }

    #[must_use]
    pub const fn suppresses_middle_auto_scroll(&self) -> bool {
        self.policy
            .contains(HitPolicyFlags::SUPPRESS_MIDDLE_AUTO_SCROLL)
    }

    #[must_use]
    pub const fn pre_dispatches_wheel(&self) -> bool {
        self.policy.contains(HitPolicyFlags::PRE_DISPATCH_WHEEL)
    }

    #[must_use]
    pub fn hit(&self, point: Vec2) -> bool {
        if !self.receive_events || !point.is_finite() || !self.bounds.is_finite() {
            return false;
        }
        if !matches!(self.shape, Shape::Bezier { .. })
            && (self.bounds.is_empty() || !self.bounds.contains_point(point))
        {
            return false;
        }
        if let Some(clip) = &self.clip {
            if !clip.contains(point) {
                return false;
            }
        }
        self.shape.contains(self.bounds, point)
    }

    pub(crate) fn rank(&self, index: usize) -> HitRank {
        (self.layer, self.z, self.order, index)
    }
}

#[must_use]
pub fn superellipse_rect_sdf(bounds: Rect, radii: [f32; 4], corner_n: f32, point: Vec2) -> f32 {
    let half = Vec2::new(bounds.size.x * 0.5, bounds.size.y * 0.5);
    if half.x <= 0.0
        || half.y <= 0.0
        || !bounds.is_finite()
        || !point.is_finite()
        || !corner_n.is_finite()
        || radii.iter().any(|r| !r.is_finite())
    {
        return f32::INFINITY;
    }
    let local = point - bounds.center();
    sd_superellipse_box([local.x, local.y], [half.x, half.y], radii, corner_n)
}

#[must_use]
pub fn rounded_rect_sdf(bounds: Rect, radii: [f32; 4], point: Vec2) -> f32 {
    superellipse_rect_sdf(bounds, radii, CORNER_N_ROUND, point)
}

#[must_use]
pub fn point_in_obb(local_rect: Rect, transform: Affine2, point: Vec2) -> bool {
    if !point.is_finite()
        || !local_rect.is_finite()
        || !transform.is_finite()
        || local_rect.is_empty()
    {
        return false;
    }
    let Some(inv) = transform.inverse() else {
        return false;
    };
    local_rect.contains_point(inv.apply(point))
}

#[must_use]
pub fn point_in_rotated_rect(local_rect: Rect, rotation: f32, point: Vec2) -> bool {
    if !point.is_finite()
        || !local_rect.is_finite()
        || !rotation.is_finite()
        || local_rect.is_empty()
    {
        return false;
    }
    let center = local_rect.center();
    let half = local_rect.size * 0.5;
    let delta = point - center;
    let local = if rotation.abs() < 1e-6 {
        delta
    } else {
        let (sin, cos) = (-rotation).sin_cos();
        delta.rotate(cos, sin)
    };
    local.x.abs() <= half.x && local.y.abs() <= half.y
}

#[must_use]
pub fn point_in_polygon(points: &[Vec2], point: Vec2) -> bool {
    if points.len() < 3 || !point.is_finite() {
        return false;
    }
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[j];
        if !a.is_finite() || !b.is_finite() {
            return false;
        }
        if (a.y > point.y) != (b.y > point.y) {
            let t = (point.y - a.y) / (b.y - a.y);
            if point.x < a.x + t * (b.x - a.x) {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

pub(crate) type HitRank = (HitLayer, u32, u32, usize);

#[inline]
pub(crate) fn pick_entry_filtered<F>(
    regions: &[HitRegion],
    point: Vec2,
    mut predicate: F,
) -> Option<(usize, &HitRegion)>
where
    F: FnMut(&HitRegion) -> bool,
{
    let mut best: Option<(HitRank, &HitRegion)> = None;
    for (index, region) in regions.iter().enumerate().rev() {
        let rank = region.rank(index);
        if best.is_some_and(|(cur_rank, _)| rank <= cur_rank) {
            continue;
        }
        if predicate(region) && region.hit(point) {
            best = Some((rank, region));
        }
    }
    best.map(|(rank, region)| (rank.3, region))
}

pub(crate) fn pick_stack_filtered<F>(
    regions: &[HitRegion],
    point: Vec2,
    mut predicate: F,
) -> Vec<&HitRegion>
where
    F: FnMut(&HitRegion) -> bool,
{
    let mut hits: SmallVec<[(usize, &HitRegion); 16]> = regions
        .iter()
        .enumerate()
        .filter(|(_, r)| predicate(r) && r.hit(point))
        .collect();
    if hits.is_empty() {
        return Vec::new();
    }
    hits.sort_by_key(|&(index, r)| core::cmp::Reverse(r.rank(index)));
    hits.into_iter().map(|(_, r)| r).collect()
}

#[must_use]
pub fn pick(regions: &[HitRegion], point: Vec2) -> Option<&HitRegion> {
    pick_entry_filtered(regions, point, |_| true).map(|(_, region)| region)
}

#[must_use]
pub fn pick_index(regions: &[HitRegion], point: Vec2) -> Option<usize> {
    pick_entry_filtered(regions, point, |_| true).map(|(index, _)| index)
}

#[must_use]
pub fn pick_stack(regions: &[HitRegion], point: Vec2) -> Vec<&HitRegion> {
    pick_stack_filtered(regions, point, |_| true)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    North,
    South,
    West,
    East,
    NorthWest,
    NorthEast,
    SouthWest,
    SouthEast,
}

impl ResizeEdge {
    #[must_use]
    pub fn cursor(self) -> CursorKind {
        match self {
            Self::North | Self::South => CursorKind::ResizeNorthSouth,
            Self::West | Self::East => CursorKind::ResizeEastWest,
            Self::NorthWest | Self::SouthEast => CursorKind::ResizeNorthWestSouthEast,
            Self::NorthEast | Self::SouthWest => CursorKind::ResizeNorthEastSouthWest,
        }
    }
}

#[must_use]
pub fn resize_edge(point: Vec2, size: Vec2, border: f32, corner: f32) -> Option<ResizeEdge> {
    if !point.is_finite()
        || !size.is_finite()
        || !border.is_finite()
        || !corner.is_finite()
        || size.x <= 0.0
        || size.y <= 0.0
        || point.x < 0.0
        || point.y < 0.0
        || point.x > size.x
        || point.y > size.y
    {
        return None;
    }
    let border = border.max(0.0).min(size.x * 0.5).min(size.y * 0.5);
    let corner = corner.max(border).min(size.x * 0.5).min(size.y * 0.5);
    let left = point.x <= border;
    let right = point.x >= size.x - border;
    let top = point.y <= border;
    let bottom = point.y >= size.y - border;
    let corner_left = point.x <= corner;
    let corner_right = point.x >= size.x - corner;
    let corner_top = point.y <= corner;
    let corner_bottom = point.y >= size.y - corner;
    if corner_left && corner_top {
        return Some(ResizeEdge::NorthWest);
    }
    if corner_right && corner_top {
        return Some(ResizeEdge::NorthEast);
    }
    if corner_left && corner_bottom {
        return Some(ResizeEdge::SouthWest);
    }
    if corner_right && corner_bottom {
        return Some(ResizeEdge::SouthEast);
    }
    if top {
        return Some(ResizeEdge::North);
    }
    if bottom {
        return Some(ResizeEdge::South);
    }
    if left {
        return Some(ResizeEdge::West);
    }
    if right {
        return Some(ResizeEdge::East);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn a_plain_rect_hits_inside_only() {
        let region = HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 50.0));
        assert!(region.hit(Vec2::new(50.0, 25.0)));
        assert!(region.hit(Vec2::new(0.0, 0.0)));
        assert!(!region.hit(Vec2::new(-1.0, 25.0)));
        assert!(!region.hit(Vec2::new(50.0, 51.0)));
    }

    #[test]
    fn rounded_corners_reject_the_corner_pixel() {
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let region = HitRegion::new(1, HitLayer::Flow, 0, bounds).with_shape(Shape::Rounded {
            radii: [20.0; 4],
            corner_n: CORNER_N_ROUND,
        });
        assert!(region.hit(Vec2::new(50.0, 50.0)));
        assert!(!region.hit(Vec2::new(1.0, 1.0)), "corner must be cut away");
        assert!(region.hit(Vec2::new(20.0, 20.0)), "inside the arc");
        assert!(rounded_rect_sdf(bounds, [20.0; 4], Vec2::new(50.0, 50.0)) < 0.0);
        assert!(rounded_rect_sdf(bounds, [20.0; 4], Vec2::new(0.0, 0.0)) > 0.0);
    }

    #[test]
    fn an_asymmetric_radius_cuts_only_its_own_corner() {
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let radii = [30.0, 0.0, 0.0, 0.0];
        assert!(rounded_rect_sdf(bounds, radii, Vec2::new(2.0, 2.0)) > 0.0);
        assert!(rounded_rect_sdf(bounds, radii, Vec2::new(98.0, 2.0)) < 0.0);
    }

    #[test]
    fn a_clip_rejects_points_outside_it() {
        let region = HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0))
            .with_clip(ClipRect::new(rect(0.0, 0.0, 50.0, 100.0)));
        assert!(region.hit(Vec2::new(25.0, 50.0)));
        assert!(!region.hit(Vec2::new(75.0, 50.0)));
    }

    #[test]
    fn a_rounded_clip_respects_its_arc() {
        let clip = ClipRect::rounded(rect(0.0, 0.0, 100.0, 100.0), 40.0);
        assert!(clip.contains(Vec2::new(50.0, 50.0)));
        assert!(!clip.contains(Vec2::new(3.0, 3.0)));
        assert!(!clip.contains(Vec2::new(-5.0, 50.0)));
    }

    #[test]
    fn higher_layers_win_regardless_of_z() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 999, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(2, HitLayer::PageChrome, 0, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        assert_eq!(pick(&regions, Vec2::new(50.0, 50.0)).unwrap().node, 2);
    }

    #[test]
    fn z_orders_within_a_layer() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 1, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(2, HitLayer::Flow, 2, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        assert_eq!(pick(&regions, Vec2::new(50.0, 50.0)).unwrap().node, 2);
    }

    #[test]
    fn equal_layer_and_z_prefers_later_registration_over_node_hash() {
        let high_hash = HitRegion::new(u64::MAX - 1, HitLayer::Flow, 5, rect(0.0, 0.0, 10.0, 10.0));
        let low_hash = HitRegion::new(1, HitLayer::Flow, 5, rect(0.0, 0.0, 10.0, 10.0));

        let forward = vec![high_hash.clone(), low_hash.clone()];
        assert_eq!(pick(&forward, Vec2::new(1.0, 1.0)).unwrap().node, 1);
        assert_eq!(pick_index(&forward, Vec2::new(1.0, 1.0)), Some(1));
        assert_eq!(
            pick_stack(&forward, Vec2::new(1.0, 1.0))
                .iter()
                .map(|r| r.node)
                .collect::<Vec<_>>(),
            vec![1, u64::MAX - 1]
        );

        let backward = vec![low_hash, high_hash];
        assert_eq!(
            pick(&backward, Vec2::new(1.0, 1.0)).unwrap().node,
            u64::MAX - 1
        );
    }

    #[test]
    fn explicit_order_overrides_registration_position_within_same_layer_and_z() {
        let higher_order =
            HitRegion::new(1, HitLayer::Flow, 5, rect(0.0, 0.0, 10.0, 10.0)).with_order(20);
        let lower_order =
            HitRegion::new(u64::MAX, HitLayer::Flow, 5, rect(0.0, 0.0, 10.0, 10.0)).with_order(10);

        let forward = vec![higher_order.clone(), lower_order.clone()];
        let backward = vec![lower_order, higher_order];
        assert_eq!(pick(&forward, Vec2::new(1.0, 1.0)).unwrap().node, 1);
        assert_eq!(pick(&backward, Vec2::new(1.0, 1.0)).unwrap().node, 1);
    }

    #[test]
    fn pass_through_regions_are_skipped() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 9, rect(0.0, 0.0, 100.0, 100.0)).pass_through(),
            HitRegion::new(2, HitLayer::Flow, 1, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        assert_eq!(pick(&regions, Vec2::new(50.0, 50.0)).unwrap().node, 2);
    }

    #[test]
    fn window_edges_start_the_matching_resize() {
        let size = Vec2::new(1000.0, 700.0);
        assert_eq!(
            resize_edge(Vec2::new(2.0, 350.0), size, 6.0, 14.0),
            Some(ResizeEdge::West)
        );
        assert_eq!(
            resize_edge(Vec2::new(500.0, 698.0), size, 6.0, 14.0),
            Some(ResizeEdge::South)
        );
        assert_eq!(
            resize_edge(Vec2::new(997.0, 3.0), size, 6.0, 14.0),
            Some(ResizeEdge::NorthEast)
        );
        assert_eq!(
            resize_edge(Vec2::new(3.0, 697.0), size, 6.0, 14.0),
            Some(ResizeEdge::SouthWest)
        );
    }

    #[test]
    fn the_window_middle_is_not_a_resize() {
        let size = Vec2::new(1000.0, 700.0);
        assert_eq!(resize_edge(Vec2::new(500.0, 350.0), size, 6.0, 14.0), None);
        assert_eq!(resize_edge(Vec2::new(-1.0, 350.0), size, 6.0, 14.0), None);
    }

    #[test]
    fn polygons_use_even_odd_fill() {
        let tri = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(0.0, 100.0),
        ];
        assert!(point_in_polygon(&tri, Vec2::new(10.0, 10.0)));
        assert!(!point_in_polygon(&tri, Vec2::new(90.0, 90.0)));
        assert!(!point_in_polygon(&tri, Vec2::new(-1.0, 10.0)));
    }

    #[test]
    fn a_bezier_stroke_hits_near_the_curve_only() {
        let quad = QuadSegment {
            p0: Vec2::new(0.0, 0.0),
            p1: Vec2::new(50.0, 100.0),
            p2: Vec2::new(100.0, 0.0),
        };
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let region = HitRegion::new(1, HitLayer::Canvas, 0, bounds).with_shape(Shape::Bezier {
            quad,
            half_width: 4.0,
        });
        assert!(region.hit(Vec2::new(50.0, 50.0)));
        assert!(!region.hit(Vec2::new(10.0, 90.0)));
    }

    #[test]
    fn the_pick_stack_is_ordered_topmost_first() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 1, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(2, HitLayer::Flow, 2, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(3, HitLayer::ImmersiveStage, 0, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        let stack = pick_stack(&regions, Vec2::new(50.0, 50.0));
        assert_eq!(
            stack.iter().map(|r| r.node).collect::<Vec<_>>(),
            vec![3, 2, 1]
        );
    }

    #[test]
    fn a_degenerate_rect_is_never_hit() {
        let region = HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, f32::NAN, 10.0));
        assert!(!region.hit(Vec2::new(0.0, 0.0)));
        assert_eq!(
            rounded_rect_sdf(rect(0.0, 0.0, f32::NAN, 1.0), [0.0; 4], Vec2::ZERO),
            f32::INFINITY
        );
    }

    #[test]
    fn rotated_obb_rejects_inflated_aabb_corners() {
        let local = rect(0.0, 0.0, 100.0, 100.0);
        let angle = core::f32::consts::FRAC_PI_4;
        let region = HitRegion::new(1, HitLayer::Canvas, 0, local).with_rotated_rect(local, angle);

        let aabb_corner = Vec2::new(-15.0, -15.0);
        assert!(region.bounds.contains_point(aabb_corner));
        assert!(!region.hit(aabb_corner));
        assert!(!point_in_rotated_rect(local, angle, aabb_corner));

        assert!(region.hit(Vec2::new(50.0, 50.0)));
        assert!(region.hit(Vec2::new(50.0, -18.0)));
        assert!(point_in_rotated_rect(local, angle, Vec2::new(50.0, -18.0)));
        assert!(!region.hit(Vec2::new(50.0, -25.0)));
    }

    #[test]
    fn obb_supports_mirrored_affine_and_rejects_singular_transform() {
        let local = rect(0.0, 0.0, 100.0, 40.0);
        let mirrored = Affine2::around(
            local.center(),
            Vec2::new(-1.0, 1.0),
            core::f32::consts::FRAC_PI_2,
            Vec2::ZERO,
        );
        let region = HitRegion::new(1, HitLayer::Canvas, 0, local).with_obb(local, mirrored);
        assert!(region.hit(Vec2::new(50.0, -25.0)));
        assert!(!region.hit(Vec2::new(5.0, 20.0)));

        let singular = Affine2::scale(Vec2::new(0.0, 1.0));
        assert!(!point_in_obb(local, singular, Vec2::new(0.0, 10.0)));
        assert!(!point_in_obb(
            rect(0.0, 0.0, 0.0, 10.0),
            Affine2::IDENTITY,
            Vec2::ZERO
        ));
    }

    #[test]
    fn debug_layer_always_wins_over_ui_and_portal_layers() {
        assert_eq!(DEBUG_LAYER.as_u8(), 255);
        let regions = vec![
            HitRegion::new(1, UI_LAYER, u32::MAX, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(
                2,
                HitLayer::TransientPopup,
                u32::MAX,
                rect(0.0, 0.0, 100.0, 100.0),
            ),
            HitRegion::new(3, DEBUG_LAYER, 0, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        assert_eq!(pick(&regions, Vec2::new(50.0, 50.0)).unwrap().node, 3);
    }

    #[test]
    fn superellipse_hit_testing_distinguishes_sharp_bevel_round_xiaomi_and_ios() {
        use unbound_math::{CORNER_N_BEVEL, CORNER_N_IOS_SQUIRCLE, CORNER_N_XIAOMI};

        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let r = 40.0;

        let sharp = HitRegion::new(1, HitLayer::Flow, 0, bounds).with_shape(Shape::Rounded {
            radii: [0.0; 4],
            corner_n: CORNER_N_ROUND,
        });
        let ios = HitRegion::new(2, HitLayer::Flow, 0, bounds)
            .with_shape(Shape::superellipse([r; 4], CORNER_N_IOS_SQUIRCLE));
        let xiaomi = HitRegion::new(3, HitLayer::Flow, 0, bounds)
            .with_shape(Shape::superellipse([r; 4], CORNER_N_XIAOMI));
        let round = HitRegion::new(4, HitLayer::Flow, 0, bounds).with_shape(Shape::rounded([r; 4]));
        let bevel = HitRegion::new(5, HitLayer::Flow, 0, bounds)
            .with_shape(Shape::superellipse([r; 4], CORNER_N_BEVEL));

        let p_sharp_only = Vec2::new(2.0, 2.0);
        assert!(sharp.hit(p_sharp_only));
        assert!(!ios.hit(p_sharp_only));
        assert!(!xiaomi.hit(p_sharp_only));
        assert!(!round.hit(p_sharp_only));
        assert!(!bevel.hit(p_sharp_only));

        let p_ios = Vec2::new(7.0, 7.0);
        assert!(sharp.hit(p_ios));
        assert!(ios.hit(p_ios));
        assert!(!xiaomi.hit(p_ios));
        assert!(!round.hit(p_ios));
        assert!(!bevel.hit(p_ios));

        let p_xiaomi = Vec2::new(10.0, 10.0);
        assert!(sharp.hit(p_xiaomi));
        assert!(ios.hit(p_xiaomi));
        assert!(xiaomi.hit(p_xiaomi));
        assert!(!round.hit(p_xiaomi));
        assert!(!bevel.hit(p_xiaomi));

        let p_round = Vec2::new(15.0, 15.0);
        assert!(sharp.hit(p_round));
        assert!(ios.hit(p_round));
        assert!(xiaomi.hit(p_round));
        assert!(round.hit(p_round));
        assert!(!bevel.hit(p_round));

        let p_all = Vec2::new(22.0, 22.0);
        assert!(sharp.hit(p_all));
        assert!(ios.hit(p_all));
        assert!(xiaomi.hit(p_all));
        assert!(round.hit(p_all));
        assert!(bevel.hit(p_all));

        let clip_bevel = ClipRect::rounded(bounds, r).with_corner_n(CORNER_N_BEVEL);
        let clip_round = ClipRect::rounded(bounds, r);
        let clip_xiaomi = ClipRect::rounded(bounds, r).with_corner_n(CORNER_N_XIAOMI);
        let clip_ios = ClipRect::rounded(bounds, r).with_corner_n(CORNER_N_IOS_SQUIRCLE);
        assert!(!clip_bevel.contains(p_round));
        assert!(clip_round.contains(p_round));
        assert!(!clip_round.contains(p_xiaomi));
        assert!(clip_xiaomi.contains(p_xiaomi));
        assert!(!clip_xiaomi.contains(p_ios));
        assert!(clip_ios.contains(p_ios));
    }

    #[test]
    fn hit_layer_projects_layer_tier_and_splits_semantics() {
        assert_eq!(HitLayer::Canvas.as_u8(), 0);
        assert_eq!(HitLayer::Debug.as_u8(), 255);
        assert_eq!(HitLayer::Canvas.to_tier(), None);
        assert_eq!(HitLayer::Debug.to_tier(), None);
        assert!(!HitLayer::Canvas.is_above_flow());
        assert!(!HitLayer::Flow.is_above_flow());
        assert!(!HitLayer::Canvas.is_portal_blocking());
        assert!(!HitLayer::Flow.is_portal_blocking());
        assert!(!HitLayer::Debug.is_portal_blocking());
        assert!(HitLayer::Debug.is_above_flow());
        assert!(HitLayer::Debug.is_debug());

        assert!(HitLayer::PageChrome.is_above_flow());
        assert!(!HitLayer::PageChrome.is_portal_blocking());

        for tier in LayerTier::ALL {
            let hit_layer = HitLayer::from_tier(tier);
            assert_eq!(hit_layer.as_u8(), (tier as u8) + 1);
            assert_eq!(hit_layer.to_tier(), Some(tier));
            assert_eq!(HitLayer::from_z(tier.base()), hit_layer);
            assert_eq!(HitLayer::from_z(tier.max()), hit_layer);
            assert_eq!(hit_layer.is_above_flow(), tier > LayerTier::Flow);
            assert_eq!(
                hit_layer.is_portal_blocking(),
                tier >= LayerTier::ImmersiveStage
            );
        }

        assert_eq!(HitLayer::from_z(DEVTOOLS_Z_BASE), HitLayer::Debug);
        assert_eq!(HitLayer::from_z(u16::MAX), HitLayer::Debug);
    }

    #[test]
    fn hit_policy_flags_default_and_builders() {
        let base = HitRegion::new(42, HitLayer::Flow, 1, rect(0.0, 0.0, 100.0, 100.0));
        assert_eq!(base.policy, HitPolicyFlags::NONE);
        assert!(!base.consumes_wheel());
        assert!(!base.suppresses_middle_auto_scroll());
        assert!(!base.pre_dispatches_wheel());

        let configured = base
            .with_consume_wheel(true)
            .with_suppress_middle_auto_scroll(true)
            .with_pre_dispatch_wheel(true);
        assert!(configured.consumes_wheel());
        assert!(configured.suppresses_middle_auto_scroll());
        assert!(configured.pre_dispatches_wheel());
        assert!(
            configured.policy.contains(
                HitPolicyFlags::CONSUME_WHEEL
                    .union(HitPolicyFlags::SUPPRESS_MIDDLE_AUTO_SCROLL)
                    .union(HitPolicyFlags::PRE_DISPATCH_WHEEL)
            )
        );

        let cleared = configured
            .with_consume_wheel(false)
            .with_suppress_middle_auto_scroll(false);
        assert!(!cleared.consumes_wheel());
        assert!(!cleared.suppresses_middle_auto_scroll());
        assert!(cleared.pre_dispatches_wheel());
    }
    #[test]
    fn pick_and_pick_index_match_pick_stack_top_across_mixed_layers_and_orders() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 10, rect(0.0, 0.0, 100.0, 100.0)).with_order(5),
            HitRegion::new(
                2,
                HitLayer::TransientPopup,
                1,
                rect(200.0, 200.0, 50.0, 50.0),
            ),
            HitRegion::new(3, HitLayer::Flow, 10, rect(0.0, 0.0, 100.0, 100.0)).with_order(2),
            HitRegion::new(4, HitLayer::Flow, 10, rect(0.0, 0.0, 100.0, 100.0)).with_order(5),
            HitRegion::new(5, HitLayer::Debug, 0, rect(20.0, 20.0, 30.0, 30.0)),
            HitRegion::new(6, HitLayer::Canvas, 99, rect(0.0, 0.0, 100.0, 100.0)),
        ];

        for pt in [
            Vec2::new(10.0, 10.0),
            Vec2::new(25.0, 25.0),
            Vec2::new(210.0, 210.0),
            Vec2::new(400.0, 400.0),
        ] {
            let stack = pick_stack(&regions, pt);
            let picked = pick(&regions, pt);
            let picked_idx = pick_index(&regions, pt);
            assert_eq!(picked.map(|r| r.node), stack.first().map(|r| r.node));
            assert_eq!(
                picked_idx.map(|idx| regions[idx].node),
                stack.first().map(|r| r.node)
            );
        }
    }
}
