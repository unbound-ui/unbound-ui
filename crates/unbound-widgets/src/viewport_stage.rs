//! 统一画板世界、画板视图特效/交互策略与扁平双层网格舞台求解器（ADR-0159）。
//!
//! 职责：
//! - 定义领域无关的两层 × 三组件视口契约：
//!   1. **画板世界类型（[`CanvasWorldKind`]）**：单元素、线性胶片流或自由可编辑世界；
//!   2. **画板视图（[`CanvasViewportSpec`] / [`ViewportEffect`] / [`InteractionPolicy`]）**：
//!      承载背景模糊、无缝平铺、采样滤波、通道隔离、网格与只读/可编辑交互策略；
//!   3. **视图组（[`ViewportStage`] / [`StageLayout`]）**：硬上限 4 窗格、最多 2 组 `StageBand` 的
//!      扁平双层网格求解器（`[0.15, 0.85]` 权重双钳制、`200×140dp` 窄窗钳制、`0.5px` 防重叠不变量）。

use serde::{Deserialize, Serialize};
use unbound_gpu::HdrChannelMode;
use unbound_math::{Rect, Vec2};

/// 视图组硬上限窗格数。
pub const MAX_STAGE_PANES: usize = 4;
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

/// 视图组内单个画板视图的唯一标识。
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
    pub const fn space_drag_pans_viewport(self) -> bool {
        true
    }
}

/// 视口背景呈现特效模式。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum ViewportBackdropEffect {
    /// 默认纯色/主题底板。
    #[default]
    ThemeSurface,
    /// 同图/同源动态高斯模糊背景（含质量档位以适配热机/GPU 帧裕度）。
    SameImageBlur {
        /// 模糊半径（逻辑像素）。
        radius_px: f32,
        /// GPU 质量档位（0 = 低 / 1 = 中 / 2 = 高）。
        quality_tier: u8,
    },
    /// 透明棋盘格底板。
    Checkerboard,
}

/// 视口无缝平铺模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewportTilingMode {
    /// 关闭平铺。
    #[default]
    Off,
    /// 双向无缝平铺。
    SeamlessRepeat,
    /// 仅水平方向无缝平铺。
    HorizontalRepeat,
    /// 仅垂直方向无缝平铺。
    VerticalRepeat,
}

/// 视口通用采样滤波模式（7 档无业务依赖枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewportFilterMode {
    /// 按缩放倍率自动切换。
    #[default]
    Auto,
    /// 最近邻（像素艺术/硬边检视）。
    Nearest,
    /// 双线性滤波。
    Bilinear,
    /// 双三次滤波。
    Bicubic,
    /// Lanczos3 高锐度重采样。
    Lanczos3,
    /// Mitchell-Netravali 平衡重采样。
    Mitchell,
    /// Catmull-Rom 锐利三次样条。
    CatmullRom,
}

/// 画板视图呈现特效集合（每个视图独立持有，支持跨视图一键同步）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportEffect {
    /// 背景呈现模式（主题底板 / 同图背景模糊 / 棋盘格）。
    pub backdrop: ViewportBackdropEffect,
    /// 无缝平铺模式。
    pub tiling: ViewportTilingMode,
    /// 7 档采样滤波模式。
    pub filter: ViewportFilterMode,
    /// 通道隔离模式（直接复用 `unbound_gpu::HdrChannelMode`）。
    pub channel_mode: HdrChannelMode,
    /// 高倍像素网格开关。
    pub pixel_grid_enabled: bool,
    /// 透明区域是否叠加棋盘格。
    pub alpha_checkerboard: bool,
}

impl Default for ViewportEffect {
    fn default() -> Self {
        Self {
            backdrop: ViewportBackdropEffect::ThemeSurface,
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

/// 扁平双层网格主轴方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StageAxis {
    /// 先按行切分，行内再按列切分。
    #[default]
    RowsFirst,
    /// 先按列切分，列内再按行切分。
    ColsFirst,
}

/// 视图组内置布局预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StagePreset {
    /// 单视口直通。
    #[default]
    Single,
    /// 左右并排双视口。
    SideBySide,
    /// 上下双视口。
    TopBottom,
    /// 2×2 四宫格。
    Grid2x2,
    /// 同源全览 + 细节双视口。
    OverviewDetail,
}

/// 扁平双层网格中的单个条带（最多包含 2 个窗格）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageBand {
    /// 条带在主轴上的归一化权重。
    pub weight: f32,
    /// 条带内各窗格 ID（1–2 个）。
    pub pane_ids: Vec<StagePaneId>,
    /// 条带内各窗格沿交叉轴的归一化权重。
    pub cell_weights: Vec<f32>,
}

/// 可拖拽分隔条的目标定位。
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

/// 求解后的单个视口矩形。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolvedPaneRect {
    /// 视口标识。
    pub pane_id: StagePaneId,
    /// 求解得到的屏幕矩形（逻辑像素）。
    pub rect: Rect,
    /// 是否低于窄窗聚焦提示阈值（`< 96dp`）。
    pub narrow_focus_hint: bool,
}

/// 求解后的分隔条几何信息。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolvedDivider {
    /// 分隔条逻辑定位。
    pub target: DividerTarget,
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

/// 扁平双层网格视图组布局器（硬上限 4 窗格、最多 2 条带）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageLayout {
    /// 主轴方向。
    pub axis: StageAxis,
    /// 当前预设标识。
    pub preset: StagePreset,
    /// 条带集合（1–2 个）。
    pub bands: Vec<StageBand>,
    /// 用户是否手动拖拽调整过分隔比例。
    pub weights_dirty: bool,
}

impl Default for StageLayout {
    fn default() -> Self {
        Self::from_preset(StagePreset::Single, &[StagePaneId(1)])
    }
}

impl StageLayout {
    /// 根据预设与窗格 ID 列表构建归一化扁平双层布局。
    #[must_use]
    pub fn from_preset(preset: StagePreset, pane_ids: &[StagePaneId]) -> Self {
        let clamped: Vec<StagePaneId> = pane_ids.iter().copied().take(MAX_STAGE_PANES).collect();
        let (axis, bands) = match (preset, clamped.len()) {
            (_, 0) => (StageAxis::RowsFirst, Vec::new()),
            (StagePreset::Single, _) | (_, 1) => (
                StageAxis::RowsFirst,
                vec![StageBand {
                    weight: 1.0,
                    pane_ids: vec![clamped[0]],
                    cell_weights: vec![1.0],
                }],
            ),
            (StagePreset::TopBottom, 2) => (
                StageAxis::RowsFirst,
                vec![
                    StageBand {
                        weight: 0.5,
                        pane_ids: vec![clamped[0]],
                        cell_weights: vec![1.0],
                    },
                    StageBand {
                        weight: 0.5,
                        pane_ids: vec![clamped[1]],
                        cell_weights: vec![1.0],
                    },
                ],
            ),
            (StagePreset::SideBySide | StagePreset::OverviewDetail, 2) => (
                StageAxis::RowsFirst,
                vec![StageBand {
                    weight: 1.0,
                    pane_ids: vec![clamped[0], clamped[1]],
                    cell_weights: vec![0.5, 0.5],
                }],
            ),
            (_, 2) => (
                StageAxis::RowsFirst,
                vec![StageBand {
                    weight: 1.0,
                    pane_ids: vec![clamped[0], clamped[1]],
                    cell_weights: vec![0.5, 0.5],
                }],
            ),
            (_, 3) => (
                StageAxis::RowsFirst,
                vec![
                    StageBand {
                        weight: 0.5,
                        pane_ids: vec![clamped[0], clamped[1]],
                        cell_weights: vec![0.5, 0.5],
                    },
                    StageBand {
                        weight: 0.5,
                        pane_ids: vec![clamped[2]],
                        cell_weights: vec![1.0],
                    },
                ],
            ),
            _ => (
                StageAxis::RowsFirst,
                vec![
                    StageBand {
                        weight: 0.5,
                        pane_ids: vec![clamped[0], clamped[1]],
                        cell_weights: vec![0.5, 0.5],
                    },
                    StageBand {
                        weight: 0.5,
                        pane_ids: vec![clamped[2], clamped[3]],
                        cell_weights: vec![0.5, 0.5],
                    },
                ],
            ),
        };
        Self {
            axis,
            preset,
            bands,
            weights_dirty: false,
        }
    }

    /// 返回当前窗格总数。
    #[must_use]
    pub fn pane_count(&self) -> usize {
        self.bands.iter().map(|b| b.pane_ids.len()).sum()
    }

    /// 拖拽指定分隔条并执行 `[0.15, 0.85]` 双钳制。
    pub fn set_divider_weight(&mut self, target: DividerTarget, raw_weight: f32) -> bool {
        let w = if raw_weight.is_finite() {
            raw_weight.clamp(STAGE_MIN_WEIGHT, STAGE_MAX_WEIGHT)
        } else {
            0.5
        };
        match target {
            DividerTarget::PrimaryBand { band_index } => {
                if band_index + 1 >= self.bands.len() {
                    return false;
                }
                self.bands[band_index].weight = w;
                self.bands[band_index + 1].weight = 1.0 - w;
                self.weights_dirty = true;
                true
            }
            DividerTarget::InnerCell {
                band_index,
                cell_index,
            } => {
                let Some(band) = self.bands.get_mut(band_index) else {
                    return false;
                };
                if cell_index + 1 >= band.cell_weights.len() {
                    return false;
                }
                band.cell_weights[cell_index] = w;
                band.cell_weights[cell_index + 1] = 1.0 - w;
                self.weights_dirty = true;
                true
            }
        }
    }

    /// 双击分隔条一键均分复位全部权重。
    pub fn reset_even_weights(&mut self) {
        let band_n = self.bands.len();
        if band_n > 0 {
            let bw = 1.0 / band_n as f32;
            for band in &mut self.bands {
                band.weight = bw;
                let cn = band.cell_weights.len();
                if cn > 0 {
                    let cw = 1.0 / cn as f32;
                    band.cell_weights.fill(cw);
                }
            }
        }
        self.weights_dirty = false;
    }

    /// 在给定容器矩形与分隔间距下求解全部视口与分隔条几何（严守零重叠不变量）。
    #[must_use]
    pub fn solve(&self, bounds: Rect, gap_dp: f32) -> SolvedStageLayout {
        let mut out = SolvedStageLayout::default();
        if self.bands.is_empty() || bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
            return out;
        }
        let gap = gap_dp.max(0.0);
        let band_count = self.bands.len();
        let band_weight_sum: f32 = self
            .bands
            .iter()
            .map(|b| b.weight.max(STAGE_MIN_WEIGHT))
            .sum::<f32>()
            .max(1e-6);

        let total_primary = match self.axis {
            StageAxis::RowsFirst => bounds.size.y,
            StageAxis::ColsFirst => bounds.size.x,
        };
        let avail_primary = (total_primary - gap * (band_count.saturating_sub(1) as f32)).max(0.0);

        let mut primary_cursor = match self.axis {
            StageAxis::RowsFirst => bounds.origin.y,
            StageAxis::ColsFirst => bounds.origin.x,
        };

        for (bi, band) in self.bands.iter().enumerate() {
            let ratio = band.weight.max(STAGE_MIN_WEIGHT) / band_weight_sum;
            let band_extent = if bi + 1 == band_count {
                let end = match self.axis {
                    StageAxis::RowsFirst => bounds.origin.y + bounds.size.y,
                    StageAxis::ColsFirst => bounds.origin.x + bounds.size.x,
                };
                (end - primary_cursor).max(0.0)
            } else {
                avail_primary * ratio
            };

            let cell_count = band.pane_ids.len();
            if cell_count > 0 {
                let cell_weight_sum: f32 = band
                    .cell_weights
                    .iter()
                    .take(cell_count)
                    .map(|w| w.max(STAGE_MIN_WEIGHT))
                    .sum::<f32>()
                    .max(1e-6);
                let total_cross = match self.axis {
                    StageAxis::RowsFirst => bounds.size.x,
                    StageAxis::ColsFirst => bounds.size.y,
                };
                let avail_cross =
                    (total_cross - gap * (cell_count.saturating_sub(1) as f32)).max(0.0);
                let mut cross_cursor = match self.axis {
                    StageAxis::RowsFirst => bounds.origin.x,
                    StageAxis::ColsFirst => bounds.origin.y,
                };

                for (ci, &pane_id) in band.pane_ids.iter().enumerate() {
                    let cw = band
                        .cell_weights
                        .get(ci)
                        .copied()
                        .unwrap_or(1.0 / cell_count as f32)
                        .max(STAGE_MIN_WEIGHT);
                    let cell_extent = if ci + 1 == cell_count {
                        let end = match self.axis {
                            StageAxis::RowsFirst => bounds.origin.x + bounds.size.x,
                            StageAxis::ColsFirst => bounds.origin.y + bounds.size.y,
                        };
                        (end - cross_cursor).max(0.0)
                    } else {
                        avail_cross * (cw / cell_weight_sum)
                    };

                    let rect = match self.axis {
                        StageAxis::RowsFirst => {
                            Rect::new(cross_cursor, primary_cursor, cell_extent, band_extent)
                        }
                        StageAxis::ColsFirst => {
                            Rect::new(primary_cursor, cross_cursor, band_extent, cell_extent)
                        }
                    };
                    out.panes.push(SolvedPaneRect {
                        pane_id,
                        rect,
                        narrow_focus_hint: rect.size.x < STAGE_NARROW_FOCUS_THRESHOLD_DP,
                    });

                    cross_cursor += cell_extent;
                    if ci + 1 < cell_count {
                        let div_rect = match self.axis {
                            StageAxis::RowsFirst => {
                                Rect::new(cross_cursor, primary_cursor, gap, band_extent)
                            }
                            StageAxis::ColsFirst => {
                                Rect::new(primary_cursor, cross_cursor, band_extent, gap)
                            }
                        };
                        out.dividers.push(SolvedDivider {
                            target: DividerTarget::InnerCell {
                                band_index: bi,
                                cell_index: ci,
                            },
                            rect: div_rect,
                            is_vertical: self.axis == StageAxis::RowsFirst,
                        });
                        cross_cursor += gap;
                    }
                }
            }

            primary_cursor += band_extent;
            if bi + 1 < band_count {
                let div_rect = match self.axis {
                    StageAxis::RowsFirst => {
                        Rect::new(bounds.origin.x, primary_cursor, bounds.size.x, gap)
                    }
                    StageAxis::ColsFirst => {
                        Rect::new(primary_cursor, bounds.origin.y, gap, bounds.size.y)
                    }
                };
                out.dividers.push(SolvedDivider {
                    target: DividerTarget::PrimaryBand { band_index: bi },
                    rect: div_rect,
                    is_vertical: self.axis == StageAxis::ColsFirst,
                });
                primary_cursor += gap;
            }
        }

        out
    }
}

/// 视图组容器快照（聚合布局拓扑、全部画板视图描述与当前聚焦视口）。
#[derive(Debug, Clone, PartialEq)]
pub struct ViewportStage {
    /// 扁平双层网格布局状态。
    pub layout: StageLayout,
    /// 当前舞台挂载的全部画板视图描述（1–4 个）。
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
    let min_side = min_side_dp.max(1.0);
    let w = (overview_image_rect.size.x / z)
        .max(min_side)
        .min(overview_image_rect.size.x.max(1.0));
    let h = (overview_image_rect.size.y / z)
        .max(min_side)
        .min(overview_image_rect.size.y.max(1.0));
    let cx = overview_image_rect.origin.x
        + overview_image_rect.size.x * detail_center_norm.x.clamp(0.0, 1.0);
    let cy = overview_image_rect.origin.y
        + overview_image_rect.size.y * detail_center_norm.y.clamp(0.0, 1.0);
    let x = (cx - w * 0.5).clamp(
        overview_image_rect.origin.x,
        (overview_image_rect.origin.x + overview_image_rect.size.x - w)
            .max(overview_image_rect.origin.x),
    );
    let y = (cy - h * 0.5).clamp(
        overview_image_rect.origin.y,
        (overview_image_rect.origin.y + overview_image_rect.size.y - h)
            .max(overview_image_rect.origin.y),
    );
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_2x2_solves_four_non_overlapping_panes_and_clamps_weights() {
        let ids = [
            StagePaneId(1),
            StagePaneId(2),
            StagePaneId(3),
            StagePaneId(4),
        ];
        let mut layout = StageLayout::from_preset(StagePreset::Grid2x2, &ids);
        assert_eq!(layout.pane_count(), 4);

        // 极端拖拽权重应被钳制至 [0.15, 0.85]。
        assert!(layout.set_divider_weight(DividerTarget::PrimaryBand { band_index: 0 }, 0.01));
        assert!((layout.bands[0].weight - STAGE_MIN_WEIGHT).abs() < 1e-5);
        assert!(layout.weights_dirty);

        let solved = layout.solve(Rect::new(0.0, 0.0, 1000.0, 800.0), 4.0);
        assert_eq!(solved.panes.len(), 4);
        assert_eq!(solved.dividers.len(), 3);

        // 严守相邻窗格零重叠不变量（容差 0.5px）。
        for i in 0..solved.panes.len() {
            for j in (i + 1)..solved.panes.len() {
                let a = solved.panes[i].rect;
                let b = solved.panes[j].rect;
                let overlap_w =
                    (a.origin.x + a.size.x).min(b.origin.x + b.size.x) - a.origin.x.max(b.origin.x);
                let overlap_h =
                    (a.origin.y + a.size.y).min(b.origin.y + b.size.y) - a.origin.y.max(b.origin.y);
                assert!(
                    overlap_w <= STAGE_SIBLING_OVERLAP_TOLERANCE_PX
                        || overlap_h <= STAGE_SIBLING_OVERLAP_TOLERANCE_PX,
                    "panes {i} and {j} overlapped: {a:?} vs {b:?}"
                );
            }
        }

        // 双击均分复位清除脏标记。
        layout.reset_even_weights();
        assert!(!layout.weights_dirty);
        assert!((layout.bands[0].weight - 0.5).abs() < 1e-5);
    }

    #[test]
    fn interaction_policy_and_effect_sync_contract() {
        assert!(InteractionPolicy::ReadOnlyInspect.left_drag_pans_viewport());
        assert!(!InteractionPolicy::ReadOnlyInspect.allows_element_transform());
        assert!(!InteractionPolicy::EditableBoard.left_drag_pans_viewport());
        assert!(InteractionPolicy::EditableBoard.allows_element_transform());

        let mut stage = ViewportStage {
            layout: StageLayout::from_preset(
                StagePreset::SideBySide,
                &[StagePaneId(1), StagePaneId(2)],
            ),
            viewports: vec![
                CanvasViewportSpec {
                    pane_id: StagePaneId(1),
                    world_kind: CanvasWorldKind::LinearFilmstrip,
                    effect: ViewportEffect {
                        backdrop: ViewportBackdropEffect::SameImageBlur {
                            radius_px: 32.0,
                            quality_tier: 2,
                        },
                        tiling: ViewportTilingMode::SeamlessRepeat,
                        filter: ViewportFilterMode::Lanczos3,
                        channel_mode: HdrChannelMode::Red,
                        pixel_grid_enabled: false,
                        alpha_checkerboard: true,
                    },
                    interaction: InteractionPolicy::ReadOnlyInspect,
                    dual_source_active: false,
                },
                CanvasViewportSpec::read_only_single(StagePaneId(2)),
            ],
            active_pane_id: Some(StagePaneId(1)),
        };

        assert!(stage.sync_effects_from_active());
        assert_eq!(stage.viewports[0].effect, stage.viewports[1].effect);
        // 世界形态仍独立保持，不因同步视觉特效而强改对侧胶片模式。
        assert_eq!(
            stage.viewports[0].world_kind,
            CanvasWorldKind::LinearFilmstrip
        );
        assert_eq!(stage.viewports[1].world_kind, CanvasWorldKind::SingleItem);
    }

    #[test]
    fn overview_red_box_clamps_inside_overview_rect() {
        let img = Rect::new(100.0, 50.0, 400.0, 200.0);
        let box_rect = compute_overview_red_box(img, 4.0, Vec2::new(0.95, 0.95), 12.0);
        assert!((box_rect.size.x - 100.0).abs() < 1e-4);
        assert!((box_rect.size.y - 50.0).abs() < 1e-4);
        assert!(box_rect.origin.x + box_rect.size.x <= img.origin.x + img.size.x + 1e-4);
        assert!(box_rect.origin.y + box_rect.size.y <= img.origin.y + img.size.y + 1e-4);
    }
}
