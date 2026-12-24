//! 确定性 2D 空间焦点寻路（`Spatial2D`）。
//!
//! 基于候选节点布局矩形 `[x, y, width, height]` 的几何中心、方向向量角度锥权重、
//! 侧轴重叠边界分级、显式四向邻居覆写与按 `FocusId::raw()` 升序的平票确定性决胜规则，
//! 支持手柄十字键与左摇杆在非网格 HUD / 菜单中自然且可复现地跳焦。

use serde::{Deserialize, Serialize};

use super::types::{FocusDirection, FocusId};

/// 节点显式四向邻居覆写表。
///
/// 当源节点在请求方向上声明了显式邻居，且该邻居存在于当前候选集合中且边界合法时，
/// 优先直接跳转至显式邻居，绕过几何评分；否则回退至 `Spatial2D` 几何寻路。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpatialNeighbors {
    /// 向上显式邻居。
    pub up: Option<FocusId>,
    /// 向下显式邻居。
    pub down: Option<FocusId>,
    /// 向左显式邻居。
    pub left: Option<FocusId>,
    /// 向右显式邻居。
    pub right: Option<FocusId>,
}

impl SpatialNeighbors {
    /// 构造空显式邻居表。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            up: None,
            down: None,
            left: None,
            right: None,
        }
    }

    /// 设置向上显式邻居。
    #[must_use]
    pub const fn with_up(mut self, target: FocusId) -> Self {
        self.up = Some(target);
        self
    }

    /// 设置向下显式邻居。
    #[must_use]
    pub const fn with_down(mut self, target: FocusId) -> Self {
        self.down = Some(target);
        self
    }

    /// 设置向左显式邻居。
    #[must_use]
    pub const fn with_left(mut self, target: FocusId) -> Self {
        self.left = Some(target);
        self
    }

    /// 设置向右显式邻居。
    #[must_use]
    pub const fn with_right(mut self, target: FocusId) -> Self {
        self.right = Some(target);
        self
    }

    /// 按方向设置显式邻居。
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

    /// 查询指定方向的显式邻居。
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

/// 参与 2D 空间焦点寻路的节点描述符（稳定标识 + 布局矩形 + 可选显式邻居）。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialNode {
    /// 节点稳定焦点标识。
    pub id: FocusId,
    /// 节点布局边界矩形 `[x, y, width, height]`。
    pub rect: [f32; 4],
    /// 可选显式四向邻居覆写。
    #[serde(default)]
    pub neighbors: SpatialNeighbors,
}

impl SpatialNode {
    /// 以布局矩形构造无显式邻居覆写的空间寻路节点。
    #[must_use]
    pub const fn new(id: FocusId, rect: [f32; 4]) -> Self {
        Self {
            id,
            rect,
            neighbors: SpatialNeighbors::new(),
        }
    }

    /// 附加完整显式邻居覆写表。
    #[must_use]
    pub const fn with_neighbors(mut self, neighbors: SpatialNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// 附加单个方向的显式邻居覆写。
    #[must_use]
    pub const fn with_neighbor(mut self, direction: FocusDirection, target: FocusId) -> Self {
        self.neighbors = self.neighbors.with_direction(direction, target);
        self
    }

    /// 返回节点的几何中心 `[cx, cy]`；若矩形非有限或宽高非正则返回 `None`。
    #[must_use]
    pub fn center(self) -> Option<[f32; 2]> {
        rect_center(self.rect)
    }
}

/// 2D 空间焦点寻路（[`Spatial2D`]）的几何评分与角度锥参数配置。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spatial2DConfig {
    /// 方向角度锥最小余弦阈值（`cos(theta)`，默认 `0.15`，约 ±81°），
    /// 低于该阈值的近乎垂直或背向候选将被过滤。
    pub min_direction_cos: f32,
    /// 侧轴无重叠间隙惩罚权重（默认 `2.5`）。
    pub cross_gap_weight: f32,
    /// 侧轴中心偏移惩罚权重（默认 `0.35`）。
    pub cross_center_weight: f32,
    /// 方向角度偏离惩罚权重（`(1.0 - cos_theta) * dist * angle_weight`，默认 `1.5`）。
    pub angle_weight: f32,
    /// 主轴中心投影距离微权重（默认 `0.1`）。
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

/// 确定性 2D 空间焦点寻路器。
///
/// 评分与决胜规则（严格全序、与输入切片顺序无关）：
/// 1. 若源节点在请求方向声明了有效显式邻居（位于 `candidates` 内且矩形合法），直接返回该邻居；
/// 2. 仅接受位于请求方向正半平面且满足角度锥余弦阈值 `cos(theta) >= min_direction_cos` 的候选；
/// 3. 侧轴投影存在重叠的候选（tier `0`）严格优于无重叠候选（tier `1`）；
/// 4. 同 tier 内按综合几何代价升序选择（融合主轴边间隙、侧轴边间隙、侧轴中心偏移、
///    角度锥偏离惩罚与主轴中心投影距离）；
/// 5. 平票时按 `FocusId::raw()` 升序确定性决胜。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spatial2D {
    /// 寻路评分与角度锥配置。
    pub config: Spatial2DConfig,
}

impl Spatial2D {
    /// 使用指定配置构造 [`Spatial2D`] 寻路器。
    #[must_use]
    pub const fn new(config: Spatial2DConfig) -> Self {
        Self { config }
    }

    /// 按四向离散方向（十字键 / 方向键）在候选节点中寻找最佳下一焦点。
    #[must_use]
    pub fn find_next(
        &self,
        origin: &SpatialNode,
        direction: FocusDirection,
        candidates: &[SpatialNode],
    ) -> Option<FocusId> {
        find_spatial_2d_candidate(origin, direction, candidates, self.config)
    }

    /// 按任意二维方向向量（左摇杆连续方向）在候选节点中寻找最佳下一焦点。
    #[must_use]
    pub fn find_next_by_vector(
        &self,
        origin: &SpatialNode,
        direction_vec: [f32; 2],
        candidates: &[SpatialNode],
    ) -> Option<FocusId> {
        find_spatial_2d_candidate_by_vector(origin, direction_vec, candidates, self.config)
    }

    /// 直接基于 `(FocusId, [x, y, width, height])` 切片执行四向 2D 空间寻路。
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

/// 按四向离散方向执行确定性 2D 空间焦点寻路（支持显式邻居覆写、角度锥权重、重叠分级与平票决胜）。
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

    // 1. 优先尊重源节点声明的显式四向邻居覆写。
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

/// 按任意二维方向向量执行确定性 2D 空间焦点寻路（适用于手柄摇杆连续方向）。
///
/// 若 `direction_vec` 非有限或模长近零（`<= 1e-6`），直接返回 `None`。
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

    // 若方向向量严格对齐四向主轴，同样支持显式邻居覆写。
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

/// 校验布局矩形 `[x, y, width, height]` 是否有限且宽高严格为正。
#[inline]
fn is_valid_rect(rect: [f32; 4]) -> bool {
    let [x, y, w, h] = rect;
    x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

/// 计算合法矩形的几何中心。
#[inline]
fn rect_center(rect: [f32; 4]) -> Option<[f32; 2]> {
    if !is_valid_rect(rect) {
        return None;
    }
    Some([rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5])
}

/// 将四向枚举映射为单位方向向量（屏幕坐标系：+X 向右，+Y 向下）。
#[inline]
const fn direction_unit_vec(direction: FocusDirection) -> [f32; 2] {
    match direction {
        FocusDirection::Up => [0.0, -1.0],
        FocusDirection::Down => [0.0, 1.0],
        FocusDirection::Left => [-1.0, 0.0],
        FocusDirection::Right => [1.0, 0.0],
    }
}

/// 判断单位向量是否精确对齐四向主轴（用于轴向精确间隙与显式邻居匹配）。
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

/// 对候选迭代器执行统一几何评分与全序决胜。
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
            // 任意 2D 向量：将两个 AABB 沿主轴 (ux, uy) 与法轴 (-uy, ux) 投影计算边间隙与重叠量。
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
