use serde::{Deserialize, Serialize};

use super::types::{FocusDirection, FocusId};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpatialNeighbors {
    pub up: Option<FocusId>,
    pub down: Option<FocusId>,
    pub left: Option<FocusId>,
    pub right: Option<FocusId>,
}

impl SpatialNeighbors {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            up: None,
            down: None,
            left: None,
            right: None,
        }
    }

    #[must_use]
    pub const fn with_up(mut self, target: FocusId) -> Self {
        self.up = Some(target);
        self
    }

    #[must_use]
    pub const fn with_down(mut self, target: FocusId) -> Self {
        self.down = Some(target);
        self
    }

    #[must_use]
    pub const fn with_left(mut self, target: FocusId) -> Self {
        self.left = Some(target);
        self
    }

    #[must_use]
    pub const fn with_right(mut self, target: FocusId) -> Self {
        self.right = Some(target);
        self
    }

    #[must_use]
    pub const fn with_direction(mut self, direction: FocusDirection, target: FocusId) -> Self {
        match direction {
            FocusDirection::Up => self.up = Some(target),
            FocusDirection::Down => self.down = Some(target),
            FocusDirection::Left => self.left = Some(target),
            FocusDirection::Right => self.right = Some(target),
        }
        self
    }

    #[must_use]
    pub const fn get(self, direction: FocusDirection) -> Option<FocusId> {
        match direction {
            FocusDirection::Up => self.up,
            FocusDirection::Down => self.down,
            FocusDirection::Left => self.left,
            FocusDirection::Right => self.right,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialNode {
    pub id: FocusId,
    pub rect: [f32; 4],
    #[serde(default)]
    pub neighbors: SpatialNeighbors,
}

impl SpatialNode {
    #[must_use]
    pub const fn new(id: FocusId, rect: [f32; 4]) -> Self {
        Self {
            id,
            rect,
            neighbors: SpatialNeighbors::new(),
        }
    }

    #[must_use]
    pub const fn with_neighbors(mut self, neighbors: SpatialNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    #[must_use]
    pub const fn with_neighbor(mut self, direction: FocusDirection, target: FocusId) -> Self {
        self.neighbors = self.neighbors.with_direction(direction, target);
        self
    }

    #[must_use]
    pub fn center(self) -> Option<[f32; 2]> {
        rect_center(self.rect)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spatial2DConfig {
    pub min_direction_cos: f32,
    pub cross_gap_weight: f32,
    pub cross_center_weight: f32,
    pub angle_weight: f32,
    pub primary_center_weight: f32,
}

impl Default for Spatial2DConfig {
    fn default() -> Self {
        Self {
            min_direction_cos: 0.15,
            cross_gap_weight: 2.5,
            cross_center_weight: 0.35,
            angle_weight: 1.5,
            primary_center_weight: 0.1,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spatial2D {
    pub config: Spatial2DConfig,
}

impl Spatial2D {
    #[must_use]
    pub const fn new(config: Spatial2DConfig) -> Self {
        Self { config }
    }

    #[must_use]
    pub fn find_next(
        &self,
        origin: &SpatialNode,
        direction: FocusDirection,
        candidates: &[SpatialNode],
    ) -> Option<FocusId> {
        find_spatial_2d_candidate(origin, direction, candidates, self.config)
    }

    #[must_use]
    pub fn find_next_by_vector(
        &self,
        origin: &SpatialNode,
        direction_vec: [f32; 2],
        candidates: &[SpatialNode],
    ) -> Option<FocusId> {
        find_spatial_2d_candidate_by_vector(origin, direction_vec, candidates, self.config)
    }

    #[must_use]
    pub fn find_next_from_rects(
        &self,
        origin_id: FocusId,
        origin_rect: [f32; 4],
        direction: FocusDirection,
        candidates: &[(FocusId, [f32; 4])],
    ) -> Option<FocusId> {
        let origin = SpatialNode::new(origin_id, origin_rect);
        let dir_vec = direction_unit_vec(direction);
        score_candidates_iter(
            &origin,
            Some(direction),
            dir_vec,
            candidates
                .iter()
                .map(|&(id, rect)| SpatialNode::new(id, rect)),
            self.config,
        )
    }
}

#[must_use]
pub fn find_spatial_2d_candidate(
    origin: &SpatialNode,
    direction: FocusDirection,
    candidates: &[SpatialNode],
    config: Spatial2DConfig,
) -> Option<FocusId> {
    if !is_valid_rect(origin.rect) {
        return None;
    }

    if let Some(explicit) = origin.neighbors.get(direction)
        && explicit != origin.id
        && candidates
            .iter()
            .any(|cand| cand.id == explicit && is_valid_rect(cand.rect))
    {
        return Some(explicit);
    }

    let dir_vec = direction_unit_vec(direction);
    score_candidates_iter(
        origin,
        Some(direction),
        dir_vec,
        candidates.iter().copied(),
        config,
    )
}

#[must_use]
pub fn find_spatial_2d_candidate_by_vector(
    origin: &SpatialNode,
    direction_vec: [f32; 2],
    candidates: &[SpatialNode],
    config: Spatial2DConfig,
) -> Option<FocusId> {
    if !is_valid_rect(origin.rect) {
        return None;
    }
    let [vx, vy] = direction_vec;
    if !vx.is_finite() || !vy.is_finite() {
        return None;
    }
    let len = vx.hypot(vy);
    if !len.is_finite() || len <= 1e-6 {
        return None;
    }
    let unit = [vx / len, vy / len];

    let aligned_dir = aligned_cardinal_direction(unit);
    if let Some(dir) = aligned_dir
        && let Some(explicit) = origin.neighbors.get(dir)
        && explicit != origin.id
        && candidates
            .iter()
            .any(|cand| cand.id == explicit && is_valid_rect(cand.rect))
    {
        return Some(explicit);
    }

    score_candidates_iter(
        origin,
        aligned_dir,
        unit,
        candidates.iter().copied(),
        config,
    )
}

#[inline]
fn is_valid_rect(rect: [f32; 4]) -> bool {
    let [x, y, w, h] = rect;
    x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

#[inline]
fn rect_center(rect: [f32; 4]) -> Option<[f32; 2]> {
    if !is_valid_rect(rect) {
        return None;
    }
    Some([rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5])
}

#[inline]
const fn direction_unit_vec(direction: FocusDirection) -> [f32; 2] {
    match direction {
        FocusDirection::Up => [0.0, -1.0],
        FocusDirection::Down => [0.0, 1.0],
        FocusDirection::Left => [-1.0, 0.0],
        FocusDirection::Right => [1.0, 0.0],
    }
}

#[inline]
fn aligned_cardinal_direction(unit: [f32; 2]) -> Option<FocusDirection> {
    const AXIS_EPS: f32 = 1e-5;
    let [ux, uy] = unit;
    if ux.abs() <= AXIS_EPS {
        if uy < 0.0 {
            return Some(FocusDirection::Up);
        }
        if uy > 0.0 {
            return Some(FocusDirection::Down);
        }
    } else if uy.abs() <= AXIS_EPS {
        if ux < 0.0 {
            return Some(FocusDirection::Left);
        }
        if ux > 0.0 {
            return Some(FocusDirection::Right);
        }
    }
    None
}

fn score_candidates_iter<I>(
    origin: &SpatialNode,
    cardinal: Option<FocusDirection>,
    unit_dir: [f32; 2],
    candidates: I,
    config: Spatial2DConfig,
) -> Option<FocusId>
where
    I: IntoIterator<Item = SpatialNode>,
{
    if !is_valid_rect(origin.rect) {
        return None;
    }
    let [ox, oy, ow, oh] = origin.rect;
    let o_min_x = ox;
    let o_min_y = oy;
    let o_max_x = ox + ow;
    let o_max_y = oy + oh;
    let o_cx = ox + ow * 0.5;
    let o_cy = oy + oh * 0.5;
    let o_hx = ow * 0.5;
    let o_hy = oh * 0.5;
    let [ux, uy] = unit_dir;
    let min_cos = if config.min_direction_cos.is_finite() {
        config.min_direction_cos.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut best: Option<((u8, f32, u64), FocusId)> = None;

    for cand in candidates {
        if cand.id == origin.id || !is_valid_rect(cand.rect) {
            continue;
        }
        let [cx, cy, cw, ch] = cand.rect;
        let c_cx = cx + cw * 0.5;
        let c_cy = cy + ch * 0.5;

        let dx = c_cx - o_cx;
        let dy = c_cy - o_cy;
        let dist = dx.hypot(dy);
        if !dist.is_finite() || dist <= 1e-6 {
            continue;
        }

        let proj = dx * ux + dy * uy;
        if proj <= 0.0 {
            continue;
        }
        let cos_theta = (proj / dist).clamp(-1.0, 1.0);
        if cos_theta < min_cos {
            continue;
        }

        let (primary_gap, sec_overlap, sec_gap, sec_center_dist) = if let Some(dir) = cardinal {
            let c_min_x = cx;
            let c_min_y = cy;
            let c_max_x = cx + cw;
            let c_max_y = cy + ch;
            match dir {
                FocusDirection::Right => (
                    (c_min_x - o_max_x).max(0.0),
                    (o_max_y.min(c_max_y) - o_min_y.max(c_min_y)).max(0.0),
                    (c_min_y - o_max_y)
                        .max(0.0)
                        .max((o_min_y - c_max_y).max(0.0)),
                    (c_cy - o_cy).abs(),
                ),
                FocusDirection::Left => (
                    (o_min_x - c_max_x).max(0.0),
                    (o_max_y.min(c_max_y) - o_min_y.max(c_min_y)).max(0.0),
                    (c_min_y - o_max_y)
                        .max(0.0)
                        .max((o_min_y - c_max_y).max(0.0)),
                    (c_cy - o_cy).abs(),
                ),
                FocusDirection::Down => (
                    (c_min_y - o_max_y).max(0.0),
                    (o_max_x.min(c_max_x) - o_min_x.max(c_min_x)).max(0.0),
                    (c_min_x - o_max_x)
                        .max(0.0)
                        .max((o_min_x - c_max_x).max(0.0)),
                    (c_cx - o_cx).abs(),
                ),
                FocusDirection::Up => (
                    (o_min_y - c_max_y).max(0.0),
                    (o_max_x.min(c_max_x) - o_min_x.max(c_min_x)).max(0.0),
                    (c_min_x - o_max_x)
                        .max(0.0)
                        .max((o_min_x - c_max_x).max(0.0)),
                    (c_cx - o_cx).abs(),
                ),
            }
        } else {
            let c_hx = cw * 0.5;
            let c_hy = ch * 0.5;
            let o_prim_r = o_hx * ux.abs() + o_hy * uy.abs();
            let c_prim_r = c_hx * ux.abs() + c_hy * uy.abs();
            let p_gap = (proj - o_prim_r - c_prim_r).max(0.0);

            let perp_dist = (dx * (-uy) + dy * ux).abs();
            let o_sec_r = o_hx * uy.abs() + o_hy * ux.abs();
            let c_sec_r = c_hx * uy.abs() + c_hy * ux.abs();
            let s_overlap = (o_sec_r + c_sec_r - perp_dist).max(0.0);
            let s_gap = (perp_dist - o_sec_r - c_sec_r).max(0.0);
            (p_gap, s_overlap, s_gap, perp_dist)
        };

        let tier = u8::from(sec_overlap <= 0.0);
        let angle_penalty = (1.0 - cos_theta) * dist * config.angle_weight;
        let score = primary_gap
            + sec_gap * config.cross_gap_weight
            + sec_center_dist * config.cross_center_weight
            + angle_penalty
            + proj * config.primary_center_weight;

        if !score.is_finite() {
            continue;
        }

        let rank = (tier, score, cand.id.raw());
        let is_better = match best {
            None => true,
            Some((best_rank, _)) => {
                rank.0 < best_rank.0
                    || (rank.0 == best_rank.0
                        && (rank.1 < best_rank.1
                            || (rank.1 == best_rank.1 && rank.2 < best_rank.2)))
            }
        };
        if is_better {
            best = Some((rank, cand.id));
        }
    }

    best.map(|(_, id)| id)
}
