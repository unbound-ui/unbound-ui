//! 统一画板世界、画板视图特效/交互策略、通用 N 叉拆分树舞台求解器与零重排卷帘覆盖层（ADR-0159）。
//!
//! 职责：
//! - 定义领域无关的两层 × 三组件视口契约：
//!   1. **画板世界类型（[`CanvasWorldKind`]）**：单元素、线性胶片流或自由可编辑世界；
//!   2. **画板视图（[`CanvasViewportSpec`] / [`ViewportEffect`] / [`InteractionPolicy`]）**：
//!      承载背景模糊、无缝平铺、采样滤波、通道隔离、网格与只读/可编辑交互策略；
//!   3. **视图组（[`ViewportStage`] / [`StageLayout`] / [`SplitNode`]）**：通用递归 N 叉拆分树，
//!      支持软上限 `MAX_STAGE_PANES = 16`（按容器尺寸与 `min_pane_size` 动态校验）、内置预设、
//!      [`DividerPath`] 局部拖拽（相邻兄弟权重守恒 + 最小尺寸钳制）与双击局部均分，保持稳定 `pane_key`；
//!   4. **零重排卷帘覆盖层（[`WipeOverlaySpec`] / [`WipeDragController`] / [`paint_wipe_overlay`]）**：
//!      Paint-only 分隔线与拖拽手柄渲染支撑，拖拽仅返回 `DirtyFlags::PAINT`（零 Taffy reflow）。

use serde::{Deserialize, Serialize};
use unbound_gpu::HdrChannelMode;
use unbound_gpu::data::{PrimType, SubElement};
use unbound_input::{HitRegion, UI_LAYER};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_world::DirtyFlags;

use crate::primitive::{instance, outlined_exempt};
use crate::splitter_bar::splitter_cursor;
use crate::{ScrollAxis, WidgetOutput};

/// 视图组软上限窗格数（按容器尺寸与 `min_pane_size` 动态校验，支持 3×3 九宫格至 4×4）。
pub const MAX_STAGE_PANES: usize = 16;
/// 视图组分隔权重最小值（防极端挤压）。
pub const STAGE_MIN_WEIGHT: f32 = 0.15;
/// 视图组分隔权重最大值（防极端挤压）。
pub const STAGE_MAX_WEIGHT: f32 = 0.85;
/// 单窗格推荐最小宽度（dp）。
pub const STAGE_MIN_PANE_WIDTH_DP: f32 = 200.0;
/// 单窗格推荐最小高度（dp）。
pub const STAGE_MIN_PANE_HEIGHT_DP: f32 = 140.0;
/// 窄窗聚焦单窗提示阈值（dp）。
pub const STAGE_NARROW_FOCUS_THRESHOLD_DP: f32 = 96.0;
/// 相邻窗格防重叠容差（px）。
pub const STAGE_SIBLING_OVERLAP_TOLERANCE_PX: f32 = 0.5;
/// 卷帘覆盖层默认绘制顺序键（位于视口图像图元之上、浮层菜单之下）。
pub const WIPE_OVERLAY_DEFAULT_Z: u16 = 740;

/// 视图组内单个画板视图的唯一标识（作为稳定 `pane_key` 参与跨帧对账）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct StagePaneId(pub u64);

impl StagePaneId {
    /// 获取原始整型标识。
    #[inline]
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// 画板世界的元素组织形态（领域无关抽象）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CanvasWorldKind {
    /// 单元素聚焦世界（如单图/单视频检视）。
    #[default]
    SingleItem,
    /// 线性连续排布世界（如照片连续渲染/胶片流）。
    LinearFilmstrip,
    /// 自由二维空间世界（如无限画布自由编排）。
    FreeformBoard,
}

/// 画板视图交互策略（决定左键拖拽、变换与破锁语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum InteractionPolicy {
    /// 只读检视态：左键拖拽平移视口，禁止拖拽/变换底层元素，支持全套视图特效与双源合成。
    #[default]
    ReadOnlyInspect,
    /// 可编辑画板态：左键框选/变换元素，`Space + 左键` 或中键平移视口，同时共享全套视图特效。
    EditableBoard,
}

impl InteractionPolicy {
    /// 左键直接拖拽是否平移视口相机。
    #[inline]
    #[must_use]
    pub const fn left_drag_pans_viewport(self) -> bool {
        matches!(self, Self::ReadOnlyInspect)
    }

    /// 是否允许选中并自由变换底层世界元素。
    #[inline]
    #[must_use]
    pub const fn allows_element_transform(self) -> bool {
        matches!(self, Self::EditableBoard)
    }

    /// 按住 `Space` 加左键拖拽是否平移视口相机。
    #[inline]
    #[must_use]
    pub const fn space_left_drag_pans_viewport(self) -> bool {
        true
    }
}

/// 画板视图背景特效配置。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportBackdropEffect {
    /// 是否启用背景模糊底图。
    pub blur_enabled: bool,
    /// 高斯模糊半径（逻辑像素）。
    pub blur_radius: f32,
    /// 模糊背景暗化强度（`[0.0, 1.0]`）。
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

/// 画板视图无缝平铺模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewportTilingMode {
    /// 关闭平铺。
    #[default]
    Off,
    /// 仅水平 X 轴平铺。
    Horizontal,
    /// 仅垂直 Y 轴平铺。
    Vertical,
    /// 双向 XY 平铺。
    Both,
}

/// 画板视图纹理采样滤波模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewportFilterMode {
    /// 自动（高倍率切最近邻像素锐利，缩小切双线性/三线性）。
    #[default]
    Auto,
    /// 强制双线性平滑采样。
    Bilinear,
    /// 强制最近邻像素采样。
    Nearest,
}

/// 单个画板视图的独立特效配置（支持多视口差异化与一键同步）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportEffect {
    /// 背景模糊配置。
    pub backdrop: ViewportBackdropEffect,
    /// 无缝平铺模式。
    pub tiling: ViewportTilingMode,
    /// 采样滤波模式。
    pub filter: ViewportFilterMode,
    /// RGBA / 单通道 / Luma 通道隔离模式。
    pub channel_mode: HdrChannelMode,
    /// 高倍率下是否启用像素网格线。
    pub pixel_grid_enabled: bool,
    /// 是否叠加 Alpha 棋盘格透明底。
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

/// 单个画板视图的轻量描述契约（供宿主按 `StagePaneId` 实例化）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasViewportSpec {
    /// 视图唯一标识。
    pub pane_id: StagePaneId,
    /// 所观测世界的元素形态。
    pub world_kind: CanvasWorldKind,
    /// 视图独立特效配置。
    pub effect: ViewportEffect,
    /// 视图交互策略（只读检视 / 可编辑画板）。
    pub interaction: InteractionPolicy,
    /// 当前是否开启单视口双源对比合成层（卷帘/洋葱皮/闪烁/差值）。
    pub dual_source_active: bool,
}

impl CanvasViewportSpec {
    /// 创建默认只读单元素检视视图。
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

/// 拆分轴向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StageAxis {
    /// 沿垂直方向（自上而下）切分行；子项间的分隔条为水平条。
    #[default]
    RowsFirst,
    /// 沿水平方向（自左而右）切分列；子项间的分隔条为竖直条。
    ColsFirst,
}

impl StageAxis {
    /// 返回正交的另一条轴向。
    #[inline]
    #[must_use]
    pub const fn cross(self) -> Self {
        match self {
            Self::RowsFirst => Self::ColsFirst,
            Self::ColsFirst => Self::RowsFirst,
        }
    }

    /// 该轴向下的分隔条是否为竖直分隔条（左右拖拽）。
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

/// 视图组内置布局预设（完整覆盖单图、双图、三等分、四宫格、六等分、九宫格、主+侧 N 副、全览+细节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StagePreset {
    /// 单视口直通。
    #[default]
    Single,
    /// 1×2 左右并排双视口。
    SideBySide,
    /// 2×1 上下双视口。
    TopBottom,
    /// 1×3 水平三等分。
    Grid1x3,
    /// 3×1 垂直三等分。
    Grid3x1,
    /// 2×2 四宫格。
    Grid2x2,
    /// 2×3 两行三列六等分。
    Grid2x3,
    /// 3×2 三行两列六等分。
    Grid3x2,
    /// 3×3 九宫格。
    Grid3x3,
    /// 主视口 + 右侧 N 副视口竖直堆叠（默认主占比 0.65，副占比 0.35）。
    MainWithSideStack,
    /// 同源全览 + 细节双视口。
    OverviewDetail,
}

/// 通用递归 N 叉拆分树节点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SplitNode {
    /// 叶子视口，持有稳定的 [`StagePaneId`]（即 `pane_key`）。
    Leaf(StagePaneId),
    /// 沿 `axis` 切分的 N 叉容器节点（`children.len() >= 1`）。
    Split {
        /// 切分主轴。
        axis: StageAxis,
        /// 有序子项列表（每个子项持有相对权重与子树）。
        children: Vec<SplitChild>,
    },
}

/// N 叉拆分树中的单个加权子项。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitChild {
    /// 相对兄弟节点的正权重（自动归一化）。
    pub weight: f32,
    /// 子树节点。
    pub node: SplitNode,
}

impl SplitChild {
    /// 构造一个加权叶子子项。
    #[must_use]
    pub const fn leaf(weight: f32, pane_id: StagePaneId) -> Self {
        Self {
            weight,
            node: SplitNode::Leaf(pane_id),
        }
    }

    /// 构造一个加权子树子项。
    #[must_use]
    pub const fn subtree(weight: f32, node: SplitNode) -> Self {
        Self { weight, node }
    }
}

impl SplitNode {
    /// 构造等权水平或垂直网格节点（`rows × cols`），按行主序填入 `pane_ids`。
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

    /// 沿指定轴向构造等权 N 叉拆分节点。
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

    /// 统计子树叶子窗格总数。
    #[must_use]
    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { children, .. } => children.iter().map(|c| c.node.pane_count()).sum(),
        }
    }

    /// 按深度优先顺序收集全部叶子窗格 ID。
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

    /// 递归归一化所有 `Split` 节点权重使之总和为 `1.0`，并折叠单子项退化节点。
    pub fn normalize(&mut self) {
        if let Self::Split { children, .. } = self {
            for child in children.iter_mut() {
                child.node.normalize();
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

    /// 计算子树沿某轴向所需的最小逻辑跨度（用于拖拽最小尺寸钳制与动态容量校验）。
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
        match self {
            Self::Leaf(id) if *id == target => {
                *self = Self::Split {
                    axis,
                    children: vec![
                        SplitChild::leaf(0.5, target),
                        SplitChild::leaf(0.5, new_pane),
                    ],
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split {
                axis: node_axis,
                children,
            } => {
                // 若目标叶子正好位于同轴父节点下，直接在其后插入平级兄弟并均分原权重，保持扁平 N 叉结构。
                if *node_axis == axis
                    && let Some(pos) = children
                        .iter()
                        .position(|c| matches!(c.node, Self::Leaf(id) if id == target))
                {
                    let half = sanitize_positive_weight(children[pos].weight) * 0.5;
                    children[pos].weight = half;
                    children.insert(pos + 1, SplitChild::leaf(half, new_pane));
                    return true;
                }
                for child in children.iter_mut() {
                    if child.node.split_leaf(target, axis, new_pane) {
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

/// 通用 N 叉拆分树中的分隔条路径定位。
///
/// 定位到 `node_path` 指向的 `Split` 节点内、`children[after_child_index]` 与
/// `children[after_child_index + 1]` 之间的局部相邻分隔条。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct DividerPath {
    /// 从根节点到所属 `Split` 节点的子索引路径（空路径表示根节点自身）。
    pub node_path: Vec<usize>,
    /// 分隔条紧邻的前一子项索引（`0..children.len() - 1`）。
    pub after_child_index: usize,
}

impl DividerPath {
    /// 构造一条分隔条路径。
    #[must_use]
    pub const fn new(node_path: Vec<usize>, after_child_index: usize) -> Self {
        Self {
            node_path,
            after_child_index,
        }
    }
}

/// 兼容旧版扁平双层网格的条带表示（可通过 [`StageLayout::to_legacy_bands`] 导出）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageBand {
    /// 条带在主轴上的归一化权重。
    pub weight: f32,
    /// 条带内各窗格 ID。
    pub pane_ids: Vec<StagePaneId>,
    /// 条带内各窗格沿交叉轴的归一化权重。
    pub cell_weights: Vec<f32>,
}

/// 兼容旧版扁平双层网格的分隔条定位枚举（两层以内自动映射到 [`DividerPath`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DividerTarget {
    /// 主轴条带间分隔条（位于 `band_index` 与 `band_index + 1` 之间）。
    PrimaryBand {
        /// 前一条带索引。
        band_index: usize,
    },
    /// 某条带内部交叉轴窗格间分隔条。
    InnerCell {
        /// 所属条带索引。
        band_index: usize,
        /// 前一窗格在条带内的索引。
        cell_index: usize,
    },
}

impl DividerTarget {
    /// 转换为通用 [`DividerPath`]。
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

/// 求解后的单个视口矩形。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolvedPaneRect {
    /// 视口标识（稳定 `pane_key`）。
    pub pane_id: StagePaneId,
    /// 求解得到的屏幕矩形（逻辑像素）。
    pub rect: Rect,
    /// 是否低于窄窗聚焦提示阈值（`< 96dp`）。
    pub narrow_focus_hint: bool,
}

/// 求解后的分隔条几何信息。
#[derive(Debug, Clone, PartialEq)]
pub struct SolvedDivider {
    /// 通用 N 叉树分隔条路径定位。
    pub path: DividerPath,
    /// 兼容旧版两层网格的逻辑定位（深度超过两层时为 `None`）。
    pub target: Option<DividerTarget>,
    /// 分隔条屏幕矩形。
    pub rect: Rect,
    /// 是否为竖向分隔条（左右拖拽）。
    pub is_vertical: bool,
}

/// 视图组一次完整布局求解输出。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SolvedStageLayout {
    /// 全部视口的求解矩形。
    pub panes: Vec<SolvedPaneRect>,
    /// 全部分隔条的求解矩形。
    pub dividers: Vec<SolvedDivider>,
}

/// 通用递归 N 叉拆分树视图组布局器（软上限 `MAX_STAGE_PANES = 16`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageLayout {
    /// 当前预设标识。
    pub preset: StagePreset,
    /// N 叉拆分树根节点（空布局为 `None`）。
    pub root: Option<SplitNode>,
    /// 单窗格最小逻辑尺寸（默认 `200×140dp`），用于动态容量校验与拖拽钳制。
    pub min_pane_size: Vec2,
    /// 用户是否手动拖拽调整过分隔比例。
    pub weights_dirty: bool,
}

impl Default for StageLayout {
    fn default() -> Self {
        Self::from_preset(StagePreset::Single, &[StagePaneId(1)])
    }
}

impl StageLayout {
    /// 根据预设与窗格 ID 列表构建归一化 N 叉拆分树布局。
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
        };
        if let Some(node) = &mut layout.root {
            node.normalize();
        }
        layout
    }

    /// 静态构造预设：单图。
    #[must_use]
    pub fn single(pane: StagePaneId) -> Self {
        Self::from_preset(StagePreset::Single, &[pane])
    }

    /// 静态构造预设：1×2 左右并排。
    #[must_use]
    pub fn grid_1x2(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::SideBySide, panes)
    }

    /// 静态构造预设：2×1 上下双视口。
    #[must_use]
    pub fn grid_2x1(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::TopBottom, panes)
    }

    /// 静态构造预设：1×3 水平三等分。
    #[must_use]
    pub fn grid_1x3(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid1x3, panes)
    }

    /// 静态构造预设：3×1 垂直三等分。
    #[must_use]
    pub fn grid_3x1(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid3x1, panes)
    }

    /// 静态构造预设：2×2 四宫格。
    #[must_use]
    pub fn grid_2x2(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid2x2, panes)
    }

    /// 静态构造预设：2×3 六等分。
    #[must_use]
    pub fn grid_2x3(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid2x3, panes)
    }

    /// 静态构造预设：3×2 六等分。
    #[must_use]
    pub fn grid_3x2(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid3x2, panes)
    }

    /// 静态构造预设：3×3 九宫格。
    #[must_use]
    pub fn grid_3x3(panes: &[StagePaneId]) -> Self {
        Self::from_preset(StagePreset::Grid3x3, panes)
    }

    /// 静态构造预设：主视口 + 右侧 N 副视口竖直堆叠（`main_ratio` 自动钳制在 `[0.15, 0.85]`）。
    #[must_use]
    pub fn main_with_side_stack(panes: &[StagePaneId], main_ratio: f32) -> Self {
        let clamped: Vec<StagePaneId> = panes.iter().copied().take(MAX_STAGE_PANES).collect();
        let mut layout = Self {
            preset: StagePreset::MainWithSideStack,
            root: Self::build_main_with_side_stack(&clamped, main_ratio),
            min_pane_size: Vec2::new(STAGE_MIN_PANE_WIDTH_DP, STAGE_MIN_PANE_HEIGHT_DP),
            weights_dirty: false,
        };
        if let Some(node) = &mut layout.root {
            node.normalize();
        }
        layout
    }

    /// 静态构造预设：同源全览 + 细节。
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

    /// 配置单窗格最小尺寸（用于动态容量校验与拖拽钳制）。
    #[must_use]
    pub const fn with_min_pane_size(mut self, min_pane_size: Vec2) -> Self {
        self.min_pane_size = min_pane_size;
        self
    }

    /// 当前布局内的窗格总数。
    #[must_use]
    pub fn pane_count(&self) -> usize {
        self.root.as_ref().map_or(0, SplitNode::pane_count)
    }

    /// 按深度优先顺序返回全部窗格 ID（稳定 `pane_key` 顺序）。
    #[must_use]
    pub fn pane_ids(&self) -> Vec<StagePaneId> {
        let mut out = Vec::with_capacity(self.pane_count());
        if let Some(root) = &self.root {
            root.collect_pane_ids(&mut out);
        }
        out
    }

    /// 按容器尺寸与 `min_pane_size` 动态计算当前可承载的最大窗格数（封顶 [`MAX_STAGE_PANES`]）。
    #[must_use]
    pub fn max_panes_for_bounds(&self, bounds: Rect, divider_gap: f32) -> usize {
        let gap = sanitize_gap(divider_gap);
        let min_w = self.min_pane_size.x.max(1.0);
        let min_h = self.min_pane_size.y.max(1.0);
        let cols = (((bounds.size.x.max(0.0) + gap) / (min_w + gap)).floor() as usize).max(1);
        let rows = (((bounds.size.y.max(0.0) + gap) / (min_h + gap)).floor() as usize).max(1);
        cols.saturating_mul(rows).clamp(1, MAX_STAGE_PANES)
    }

    /// 检查在当前容器尺寸与 `min_pane_size` 约束下，是否还能继续拆分指定窗格。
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

    /// 在指定窗格旁沿 `axis` 拆分出新窗格 `new_pane`（受软上限与容器动态容量保护），
    /// 保持既有窗格 `pane_key` 完全稳定。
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

    /// 移除指定窗格并自动折叠退化父节点，其余窗格 `pane_key` 保持稳定。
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

    /// 局部拖拽指定 [`DividerPath`]：仅调整 `children[i]` 与 `children[i+1]`，
    /// 严格保证 `w[i] + w[i+1]` 恒定（不影响其余兄弟），并按子树最小尺寸与权重下界钳制。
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

    /// 设置指定 [`DividerPath`] 相邻两兄弟内部的局部比例 `left_ratio`（自动钳制在 `[0.15, 0.85]`，
    /// 保持 `w[i] + w[i+1]` 恒定）。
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

    /// 双击分隔条局部均分：仅将 `path` 指向的相邻两兄弟权重均分（`w[i] = w[i+1] = pair_sum * 0.5`），
    /// 不干扰其他兄弟节点。
    pub fn reset_divider_even(&mut self, path: &DividerPath) -> bool {
        self.set_divider_pair_ratio(path, 0.5)
    }

    /// 兼容旧版 API：按 [`DividerTarget`] 设置相邻权重比例（`[0.15, 0.85]`）。
    pub fn set_divider_ratio(&mut self, target: DividerTarget, ratio: f32) {
        let _ = self.set_divider_pair_ratio(&target.to_path(), ratio);
    }

    /// 兼容旧版 API：将全部拆分节点的全部子项恢复均分并清除 `weights_dirty`。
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

    /// 指针命中测试：返回命中的分隔条（支持额外命中容差 `hit_slop_dp`）。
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

    /// 指针命中测试：返回命中的窗格 ID。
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

    /// 兼容旧版两层结构：导出顶层条带视图（深度超过两层的子树展平为所在条带内的叶子列表）。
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

    /// 在给定舞台边界 `bounds` 与分隔条间隙 `divider_gap` 下求解全部视口与分隔条矩形。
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

/// 视图组容器快照（聚合布局拓扑、全部画板视图描述与当前聚焦视口）。
#[derive(Debug, Clone, PartialEq)]
pub struct ViewportStage {
    /// N 叉拆分树布局状态。
    pub layout: StageLayout,
    /// 当前舞台挂载的全部画板视图描述（1..=16 个）。
    pub viewports: Vec<CanvasViewportSpec>,
    /// 当前聚焦视口标识。
    pub active_pane_id: Option<StagePaneId>,
}

impl ViewportStage {
    /// 创建单视口默认舞台。
    #[must_use]
    pub fn single(pane_id: StagePaneId) -> Self {
        Self {
            layout: StageLayout::from_preset(StagePreset::Single, &[pane_id]),
            viewports: vec![CanvasViewportSpec::read_only_single(pane_id)],
            active_pane_id: Some(pane_id),
        }
    }

    /// 将当前聚焦视口的 [`ViewportEffect`] 一键同步到其余全部视口。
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

/// 计算全览视口内细节取景红框的投影矩形（纯归一化数学，供同源「全览 + 细节」使用）。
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

/// Paint-only 卷帘分隔线/手柄渲染描述符。
///
/// 由纯 GPU 图元直接绘制在视口内容之上，拖拽时仅更新 `split` 并触发 [`DirtyFlags::PAINT`]，
/// 彻底避免修改 Taffy 节点 `inset` 导致的布局重排风暴。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WipeOverlaySpec {
    /// 对比舞台/子视口的实际逻辑矩形（与 GPU `CompareDiffParams::wipe_clip_rect` 共享同一真源）。
    pub stage_rect: Rect,
    /// 归一化卷帘分割位置（`[0.0, 1.0]`）。
    pub split: f32,
    /// 是否为垂直卷帘（`false` = 竖直分割线左右拖拽，`true` = 水平分割线上下拖拽）。
    pub vertical_wipe: bool,
    /// 分割线厚度（逻辑像素，默认 `2.0`）。
    pub line_thickness_dp: f32,
    /// 居中圆形拖拽手柄直径（逻辑像素，默认 `28.0`）。
    pub handle_diameter_dp: f32,
    /// 指针命中容差半宽（逻辑像素，默认 `12.0`）。
    pub hit_slop_dp: f32,
    /// 当前是否悬停。
    pub hovered: bool,
    /// 当前是否正在拖拽。
    pub dragging: bool,
    /// 绘制顺序键（默认 [`WIPE_OVERLAY_DEFAULT_Z`]）。
    pub z: u16,
}

impl WipeOverlaySpec {
    /// 以默认视觉尺寸构造卷帘覆盖层描述符。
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

    /// 求解分隔线、手柄、命中热区与 GPU `wipe_clip_rect` 坐标（单一坐标真源）。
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

    /// 将屏幕逻辑指针坐标转换为归一化卷帘分割比例 `[0.0, 1.0]`。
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

    /// 判断指针是否命中卷帘分隔线或居中拖拽手柄。
    #[must_use]
    pub fn hit_test(&self, pointer: Vec2) -> bool {
        let solved = self.solve();
        solved.hit_rect.contains_point(pointer) || solved.handle_rect.contains_point(pointer)
    }
}

/// 卷帘覆盖层求解结果（供 GPU 对比参数与 Paint-only 渲染器共享同一坐标真源）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolvedWipeOverlay {
    /// 钳位后的归一化卷帘比例 `[0.0, 1.0]`。
    pub split: f32,
    /// 分割线在屏幕逻辑空间中的轴向像素位置。
    pub split_axis_px: f32,
    /// 分割线绘制矩形。
    pub line_rect: Rect,
    /// 居中圆形拖拽手柄矩形。
    pub handle_rect: Rect,
    /// 扩展后的指针命中热区矩形。
    pub hit_rect: Rect,
    /// 与 [`unbound_gpu::CompareDiffParams::wipe_clip_rect`] 严格对齐的逻辑裁剪矩形。
    pub wipe_clip_rect: [f32; 4],
}

/// Paint-only 卷帘拖拽状态更新结果（严禁包含 [`DirtyFlags::LAYOUT`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WipeDragStep {
    /// 更新后的归一化卷帘比例 `[0.0, 1.0]`。
    pub split: f32,
    /// 所需的脏标记（仅可能为空或 [`DirtyFlags::PAINT`]，绝不触发 Taffy 重排）。
    pub dirty: DirtyFlags,
}

/// 零重排卷帘拖拽状态机（仅维护 `split` / `hovered` / `dragging`，每次更新仅标脏 `PAINT`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WipeDragController {
    /// 当前归一化卷帘比例 `[0.0, 1.0]`。
    pub split: f32,
    /// 是否为垂直卷帘。
    pub vertical_wipe: bool,
    /// 指针是否悬停在分隔线/手柄上。
    pub hovered: bool,
    /// 是否处于拖拽态。
    pub dragging: bool,
}

impl Default for WipeDragController {
    fn default() -> Self {
        Self::new(0.5, false)
    }
}

impl WipeDragController {
    /// 构造卷帘拖拽控制器。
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

    /// 构造当前帧对应的 Paint-only [`WipeOverlaySpec`]。
    #[must_use]
    pub const fn overlay_spec(&self, stage_rect: Rect) -> WipeOverlaySpec {
        let mut spec = WipeOverlaySpec::new(stage_rect, self.split, self.vertical_wipe);
        spec.hovered = self.hovered;
        spec.dragging = self.dragging;
        spec
    }

    /// 处理指针按下：命中分隔线或手柄时进入拖拽态，返回仅含 `PAINT` 的脏标记。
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

    /// 处理指针移动：拖拽中直接更新 `split` 并返回 `DirtyFlags::PAINT`（零 Taffy reflow）。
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

    /// 处理指针抬起：结束拖拽态并触发一次 `PAINT` 重绘手柄外观。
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

    /// 双击分隔线/手柄快捷复位至 `0.5`（仅触发 `DirtyFlags::PAINT`）。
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

/// 发射 Paint-only 卷帘分隔线与拖拽手柄图元（零 Taffy 节点、零布局重排）。
///
/// 返回的 [`WidgetOutput`] 包含：
/// - 分割线主干图元（2px 实线）；
/// - 居中圆形拖拽手柄图元（带外描边、阴影与双条抓握指示）；
/// - 带 `ResizeEastWest` / `ResizeNorthSouth` 光标的指针命中热区。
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

    // 1. 分割线主干（2px 实线）。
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

    // 2. 居中圆形手柄（带描边与轻微阴影，标记 CORNER_EXEMPT 保持圆润）。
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

    // 3. 手柄内部双条抓握刻度。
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

    // 4. 命中热区（光标按卷帘轴向复用 SplitterBar 统一光标契约）。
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

        // 1x3 三等分
        let l1x3 = StageLayout::grid_1x3(&ids[..3]);
        assert_eq!(l1x3.pane_count(), 3);
        let s1x3 = l1x3.solve(bounds, 6.0);
        assert_eq!(s1x3.panes.len(), 3);
        assert_eq!(s1x3.dividers.len(), 2);
        assert_non_overlapping_inside(&s1x3, bounds);

        // 2x3 六等分
        let l2x3 = StageLayout::grid_2x3(&ids[..6]);
        assert_eq!(l2x3.pane_count(), 6);
        let s2x3 = l2x3.solve(bounds, 4.0);
        assert_eq!(s2x3.panes.len(), 6);
        assert_non_overlapping_inside(&s2x3, bounds);

        // 3x3 九宫格
        let l3x3 = StageLayout::grid_3x3(&ids[..9]);
        assert_eq!(l3x3.pane_count(), 9);
        let s3x3 = l3x3.solve(bounds, 4.0);
        assert_eq!(s3x3.panes.len(), 9);
        assert_non_overlapping_inside(&s3x3, bounds);

        // 主 + 侧 3 副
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

        // 拖拽第 0 条分隔条向右 100px：仅调整第 0、1 窗格，第 2 窗格纹丝不动。
        assert!(layout.drag_divider(&div0, 100.0, bounds, 0.0));
        let after = layout.solve(bounds, 0.0);
        assert!((after.panes[2].rect.size.x - third_w_before).abs() < 1e-3);
        assert!((after.panes[0].rect.size.x + after.panes[1].rect.size.x - pair_w_before).abs() < 1e-3);
        assert!((after.panes[0].rect.size.x - 400.0).abs() < 1e-2);
        assert!((after.panes[1].rect.size.x - 200.0).abs() < 1e-2);

        // 继续猛拉向右 500px：受 min_pane_size.x = 200dp 钳制，窗格 1 不得低于 200dp。
        let _ = layout.drag_divider(&div0, 500.0, bounds, 0.0);
        let clamped = layout.solve(bounds, 0.0);
        assert!(clamped.panes[1].rect.size.x >= STAGE_MIN_PANE_WIDTH_DP - 1e-2);
        assert!((clamped.panes[2].rect.size.x - third_w_before).abs() < 1e-3);

        // 双击第 0 条分隔条局部均分：仅恢复 0/1 相等，仍不改动窗格 2。
        assert!(layout.reset_divider_even(&div0));
        let reset = layout.solve(bounds, 0.0);
        assert!((reset.panes[0].rect.size.x - reset.panes[1].rect.size.x).abs() < 1e-2);
        assert!((reset.panes[2].rect.size.x - third_w_before).abs() < 1e-3);
    }

    #[test]
    fn dynamic_split_and_remove_respect_bounds_capacity_and_stable_keys() {
        let small = Rect::new(0.0, 0.0, 420.0, 300.0);
        let mut layout = StageLayout::single(StagePaneId(10));
        assert_eq!(layout.max_panes_for_bounds(small, 4.0), 4);
        assert!(layout.split_pane(StagePaneId(10), StageAxis::ColsFirst, StagePaneId(20), small, 4.0));
        assert_eq!(layout.pane_ids(), vec![StagePaneId(10), StagePaneId(20)]);

        // 在 420dp 宽度内继续水平切分窗格 10（208dp < 2*200+4）应被动态拒绝。
        assert!(!layout.split_pane(StagePaneId(10), StageAxis::ColsFirst, StagePaneId(30), small, 4.0));
        // 垂直切分窗格 10（300dp >= 2*140+4）应允许。
        assert!(layout.split_pane(StagePaneId(10), StageAxis::RowsFirst, StagePaneId(30), small, 4.0));
        assert_eq!(layout.pane_ids(), vec![StagePaneId(10), StagePaneId(30), StagePaneId(20)]);

        // 移除窗格 30 后，窗格 10 与 20 的稳定 pane_key 保持不变。
        assert!(layout.remove_pane(StagePaneId(30)));
        assert_eq!(layout.pane_ids(), vec![StagePaneId(10), StagePaneId(20)]);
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

        // 指针按下命中中线（x = 640, y = 380）：仅返回 DirtyFlags::PAINT，绝不含 LAYOUT。
        let down = ctrl.on_pointer_down(stage, Vec2::new(640.0, 380.0));
        assert!(ctrl.dragging);
        assert_eq!(down.dirty, DirtyFlags::PAINT);
        assert!(!down.dirty.contains(DirtyFlags::LAYOUT));

        // 拖拽至 x = 840（归一化 0.75）：仅返回 DirtyFlags::PAINT。
        let mv = ctrl.on_pointer_move(stage, Vec2::new(840.0, 380.0));
        assert!((mv.split - 0.75).abs() < 1e-4);
        assert_eq!(mv.dirty, DirtyFlags::PAINT);
        assert!(!mv.dirty.contains(DirtyFlags::LAYOUT));

        // 发射 Paint-only 图元：线 + 手柄 + 2 条抓握刻度 = 4 个图元，命中热区带 ResizeEastWest 光标。
        let spec = ctrl.overlay_spec(stage);
        let solved = spec.solve();
        assert_eq!(solved.wipe_clip_rect, [240.0, 80.0, 800.0, 600.0]);
        assert!((solved.split_axis_px - 840.0).abs() < 1e-3);
        let out = paint_wipe_overlay(42, &spec);
        assert_eq!(out.primitives.len(), 4);
        let hit = out.hit.expect("wipe overlay should emit hit region");
        assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));

        // 抬起 + 双击复位至 0.5：均仅触发 PAINT。
        let up = ctrl.on_pointer_up();
        assert!(!ctrl.dragging);
        assert_eq!(up.dirty, DirtyFlags::PAINT);
        let dbl = ctrl.on_double_click();
        assert!((dbl.split - 0.5).abs() < 1e-4);
        assert_eq!(dbl.dirty, DirtyFlags::PAINT);
    }
}
