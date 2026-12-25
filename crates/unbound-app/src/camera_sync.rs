//! 多视口相机联动组、归一化/物理 1:1 切换与正交双源 UV 反投影（ADR-0159）。
//!
//! 职责：
//! - 提供领域无关的多视口相机联动三态（[`CameraSyncMode::Synced`] / [`CameraSyncMode::Independent`] /
//!   [`CameraSyncMode::OverviewDetail`]）与双坐标系缩放同步（[`SyncScaleSpace`]）；
//! - 统一 Hover 滚轮优先、Focus 键盘广播与 `Alt` 临时破锁路由（严禁劫持 `Alt+I`、`Alt+N`、`Alt+0`）；
//! - 提供任意缩放（含 `zoom <= 1.0` 留边）、任意旋转与水平/垂直镜像下的规范正交双源采样 UV 求解。

use serde::{Deserialize, Serialize};
use unbound_math::{Rect, Vec2};

use crate::canvas_camera::apply_ortho_view_inverse;

/// 多视口相机同步默认最小缩放倍率（5%）。
pub const DEFAULT_MIN_SYNC_ZOOM: f32 = 0.05;
/// 多视口相机同步默认最大缩放倍率（6400%）。
pub const DEFAULT_MAX_SYNC_ZOOM: f32 = 64.0;

/// 相机联动组三态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CameraSyncMode {
    /// 多视口同步联动缩放与平移。
    Synced,
    /// 各视口完全独立操控。
    #[default]
    Independent,
    /// 全览 + 细节预设：全览视口锁定适应窗口，拖拽红框反向平移细节视口。
    OverviewDetail,
}

/// 同步缩放坐标系模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SyncScaleSpace {
    /// 归一化适配空间（默认：`Contain` 基准为 `1.0x`，按归一化中心平移）。
    #[default]
    NormalizedFit,
    /// 物理像素 1:1 同步（直接按绝对缩放倍率对齐）。
    PhysicalOneToOne,
}

/// 相机联动输入事件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StageCameraInput {
    /// 按指定乘数缩放（例如滚轮 `1.2` 或快捷键缩放）。
    ZoomBy {
        /// 缩放乘数。
        factor: f32,
    },
    /// 以指针相对视口中心的偏移为锚点缩放，保持锚点下的图像纹素屏幕位置不动。
    ZoomAt {
        /// 缩放乘数。
        factor: f32,
        /// 锚点相对视口中心的屏幕偏移（`pointer - viewport_rect.center()`）。
        anchor_offset: Vec2,
    },
    /// 设置绝对缩放倍率（自动钳制至 `[DEFAULT_MIN_SYNC_ZOOM, DEFAULT_MAX_SYNC_ZOOM]`）。
    SetZoom {
        /// 目标缩放倍率。
        zoom: f32,
    },
    /// 按增量平移视口中心。
    PanBy {
        /// 平移增量向量。
        delta: Vec2,
    },
    /// 拖动全览视口中的细节红框，反向平移细节视口。
    DragOverviewRedBox {
        /// 红框在全览空间内的位移增量。
        red_box_delta: Vec2,
        /// 细节视口当前缩放倍率比例。
        detail_scale_factor: f32,
    },
}

/// 参与多视口相机联动的最小视口相机状态切片。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncedPaneCamera {
    /// 视口/窗格唯一标识。
    pub pane_id: u64,
    /// 当前缩放倍率。
    pub zoom: f32,
    /// 视口中心偏移。
    pub center: Vec2,
    /// 顺时针旋转角度（度）。
    pub rotation_deg: f32,
    /// 水平镜像标记。
    pub flip_x: bool,
    /// 垂直镜像标记。
    pub flip_y: bool,
}

impl SyncedPaneCamera {
    /// 构造默认单位视口相机切片。
    #[must_use]
    pub const fn new(pane_id: u64) -> Self {
        Self {
            pane_id,
            zoom: 1.0,
            center: Vec2::ZERO,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
        }
    }

    /// 以相对视口中心的屏幕偏移 `anchor_offset` 为锚点执行缩放，返回实际缩放比（`new_zoom / old_zoom`）。
    ///
    /// 依据正交屏幕空间不变式 `(anchor_offset - center) / zoom = const`，
    /// 对任意旋转与镜像均严格保持指针下方图像纹素不动。
    pub fn zoom_at_offset(&mut self, factor: f32, anchor_offset: Vec2) -> f32 {
        let old_zoom = clamp_sync_zoom(self.zoom);
        let safe_factor = if factor.is_finite() && factor > 0.0 {
            factor
        } else {
            1.0
        };
        let new_zoom = clamp_sync_zoom(old_zoom * safe_factor);
        let ratio = if old_zoom > 1e-6 {
            new_zoom / old_zoom
        } else {
            1.0
        };
        let safe_anchor = if anchor_offset.x.is_finite() && anchor_offset.y.is_finite() {
            anchor_offset
        } else {
            Vec2::ZERO
        };
        let safe_center = if self.center.x.is_finite() && self.center.y.is_finite() {
            self.center
        } else {
            Vec2::ZERO
        };
        self.zoom = new_zoom;
        self.center = safe_anchor - (safe_anchor - safe_center) * ratio;
        ratio
    }

    /// 以窗口/画布坐标 `pointer` 在 `viewport_rect` 内执行鼠标锚点缩放。
    pub fn zoom_at(&mut self, factor: f32, pointer: Vec2, viewport_rect: Rect) -> f32 {
        self.zoom_at_offset(factor, anchor_offset_in_viewport(pointer, viewport_rect))
    }
}

/// 将指针坐标换算为相对视口中心的屏幕偏移（非法浮点输入回退为零向量）。
#[inline]
#[must_use]
pub fn anchor_offset_in_viewport(pointer: Vec2, viewport_rect: Rect) -> Vec2 {
    let center = viewport_rect.center();
    let offset = pointer - center;
    if offset.x.is_finite() && offset.y.is_finite() {
        offset
    } else {
        Vec2::ZERO
    }
}

/// 将缩放倍率钳制到合法多视口同步区间 `[DEFAULT_MIN_SYNC_ZOOM, DEFAULT_MAX_SYNC_ZOOM]`。
#[inline]
#[must_use]
pub fn clamp_sync_zoom(zoom: f32) -> f32 {
    if !zoom.is_finite() {
        return 1.0;
    }
    zoom.clamp(DEFAULT_MIN_SYNC_ZOOM, DEFAULT_MAX_SYNC_ZOOM)
}

/// 判断组合键是否为全局保留的 `Alt` 快捷键，严禁被临时破锁逻辑劫持。
///
/// 明确保留：`Alt+I`（信息面板）、`Alt+N`（鸟瞰导航）、`Alt+0`（适应/复位）。
#[must_use]
pub fn is_reserved_global_alt_shortcut(alt_held: bool, key: char) -> bool {
    if !alt_held {
        return false;
    }
    matches!(key.to_ascii_lowercase(), 'i' | 'n' | '0')
}

/// 解析滚轮缩放目标视口：Hover 优先，无悬停时回退至 Focus。
#[must_use]
pub const fn resolve_wheel_target(
    hovered_pane_id: Option<u64>,
    focused_pane_id: Option<u64>,
) -> Option<u64> {
    if hovered_pane_id.is_some() {
        hovered_pane_id
    } else {
        focused_pane_id
    }
}

/// 解析键盘几何操作的目标视口列表。
///
/// - `Synced` 且未按住 `Alt` 时广播至全部非全览视口；
/// - 其余情况（含 `Alt` 临时破锁）仅作用于当前聚焦视口。
#[must_use]
pub fn resolve_keyboard_targets(
    group: &CameraSyncGroup,
    focused_pane_id: Option<u64>,
    all_pane_ids: &[u64],
    alt_held: bool,
) -> Vec<u64> {
    let Some(focus) = focused_pane_id else {
        return Vec::new();
    };
    if group.mode == CameraSyncMode::Synced && !alt_held {
        all_pane_ids
            .iter()
            .copied()
            .filter(|id| group.overview_pane_id != Some(*id))
            .collect()
    } else {
        vec![focus]
    }
}

/// 多视口相机联动组状态机（零业务依赖纯数学核心）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CameraSyncGroup {
    /// 当前联动三态。
    pub mode: CameraSyncMode,
    /// 缩放同步坐标系。
    pub scale_space: SyncScaleSpace,
    /// 全览模式下的全览视口 ID（锁定适应窗口，不跟随细节联动）。
    pub overview_pane_id: Option<u64>,
    /// 全览模式下的细节视口 ID。
    pub detail_pane_id: Option<u64>,
}

impl CameraSyncGroup {
    /// 创建处于指定模式的联动组。
    #[must_use]
    pub const fn new(mode: CameraSyncMode) -> Self {
        Self {
            mode,
            scale_space: SyncScaleSpace::NormalizedFit,
            overview_pane_id: None,
            detail_pane_id: None,
        }
    }

    /// 配置全览 + 细节预设绑定的视口对。
    pub fn set_overview_detail(&mut self, overview_pane_id: u64, detail_pane_id: u64) {
        self.mode = CameraSyncMode::OverviewDetail;
        self.overview_pane_id = Some(overview_pane_id);
        self.detail_pane_id = Some(detail_pane_id);
    }

    /// 切换联动模式；切换至 `Synced` 瞬间执行 Snap-to-Focus（不动全览视口）。
    pub fn set_mode(
        &mut self,
        mode: CameraSyncMode,
        focused_pane_id: Option<u64>,
        panes: &mut [SyncedPaneCamera],
    ) {
        self.mode = mode;
        if mode != CameraSyncMode::OverviewDetail {
            self.overview_pane_id = None;
            self.detail_pane_id = None;
        }
        if mode == CameraSyncMode::Synced {
            self.snap_to_focus(focused_pane_id, panes);
        }
    }

    /// 将全部非全览视口的缩放与中心对齐至当前聚焦视口（Snap-to-Focus）。
    pub fn snap_to_focus(&self, focused_pane_id: Option<u64>, panes: &mut [SyncedPaneCamera]) {
        let Some(focus_id) = focused_pane_id else {
            return;
        };
        let Some(src) = panes.iter().copied().find(|p| p.pane_id == focus_id) else {
            return;
        };
        let target_zoom = clamp_sync_zoom(src.zoom);
        let target_center = src.center;
        for pane in panes.iter_mut() {
            if pane.pane_id == focus_id || self.overview_pane_id == Some(pane.pane_id) {
                continue;
            }
            pane.zoom = target_zoom;
            pane.center = target_center;
        }
    }

    /// 以鼠标锚点缩放并按当前联动策略广播至同组 N 个窗格，返回发生变更的视口 ID 列表。
    pub fn zoom_at(
        &self,
        source_pane_id: u64,
        factor: f32,
        pointer: Vec2,
        viewport_rect: Rect,
        alt_held: bool,
        panes: &mut [SyncedPaneCamera],
    ) -> Vec<u64> {
        let anchor_offset = anchor_offset_in_viewport(pointer, viewport_rect);
        self.apply_input(
            source_pane_id,
            StageCameraInput::ZoomAt {
                factor,
                anchor_offset,
            },
            alt_held,
            panes,
        )
    }

    /// 应用一条相机联动输入事件，返回发生变更的视口 ID 列表。
    pub fn apply_input(
        &self,
        source_pane_id: u64,
        input: StageCameraInput,
        alt_held: bool,
        panes: &mut [SyncedPaneCamera],
    ) -> Vec<u64> {
        if let StageCameraInput::DragOverviewRedBox {
            red_box_delta,
            detail_scale_factor,
        } = input
        {
            if self.mode != CameraSyncMode::OverviewDetail {
                return Vec::new();
            }
            let Some(detail_id) = self.detail_pane_id else {
                return Vec::new();
            };
            let Some(detail) = panes.iter_mut().find(|p| p.pane_id == detail_id) else {
                return Vec::new();
            };
            let factor = if detail_scale_factor.is_finite() && detail_scale_factor.abs() > 1e-4 {
                detail_scale_factor
            } else {
                1.0
            };
            let delta = Vec2::new(-red_box_delta.x * factor, -red_box_delta.y * factor);
            detail.center += delta;
            return vec![detail_id];
        }

        if self.mode == CameraSyncMode::OverviewDetail
            && self.overview_pane_id == Some(source_pane_id)
        {
            return Vec::new();
        }

        let Some(src_idx) = panes.iter().position(|p| p.pane_id == source_pane_id) else {
            return Vec::new();
        };
        let old_zoom = clamp_sync_zoom(panes[src_idx].zoom);
        let (new_zoom, pan_delta, zoom_anchor) = match input {
            StageCameraInput::ZoomBy { factor } => {
                let f = if factor.is_finite() && factor > 0.0 {
                    factor
                } else {
                    1.0
                };
                (clamp_sync_zoom(old_zoom * f), Vec2::ZERO, None)
            }
            StageCameraInput::ZoomAt {
                factor,
                anchor_offset,
            } => {
                let f = if factor.is_finite() && factor > 0.0 {
                    factor
                } else {
                    1.0
                };
                let anchor = if anchor_offset.x.is_finite() && anchor_offset.y.is_finite() {
                    anchor_offset
                } else {
                    Vec2::ZERO
                };
                (clamp_sync_zoom(old_zoom * f), Vec2::ZERO, Some(anchor))
            }
            StageCameraInput::SetZoom { zoom } => (clamp_sync_zoom(zoom), Vec2::ZERO, None),
            StageCameraInput::PanBy { delta } => {
                let d = if delta.x.is_finite() && delta.y.is_finite() {
                    delta
                } else {
                    Vec2::ZERO
                };
                (old_zoom, d, None)
            }
            StageCameraInput::DragOverviewRedBox { .. } => unreachable!(),
        };
        let zoom_ratio = if old_zoom > 1e-6 {
            new_zoom / old_zoom
        } else {
            1.0
        };

        let broadcast = self.mode == CameraSyncMode::Synced && !alt_held;
        let mut touched = Vec::new();
        for pane in panes.iter_mut() {
            let is_source = pane.pane_id == source_pane_id;
            if !is_source && (!broadcast || self.overview_pane_id == Some(pane.pane_id)) {
                continue;
            }
            let prev_pane_zoom = clamp_sync_zoom(pane.zoom);
            let target_zoom = match input {
                StageCameraInput::SetZoom { .. } => new_zoom,
                StageCameraInput::ZoomBy { .. } | StageCameraInput::ZoomAt { .. } => {
                    match self.scale_space {
                        SyncScaleSpace::NormalizedFit => {
                            clamp_sync_zoom(prev_pane_zoom * zoom_ratio)
                        }
                        SyncScaleSpace::PhysicalOneToOne => {
                            if is_source {
                                new_zoom
                            } else {
                                clamp_sync_zoom(prev_pane_zoom * zoom_ratio)
                            }
                        }
                    }
                }
                StageCameraInput::PanBy { .. } => prev_pane_zoom,
                StageCameraInput::DragOverviewRedBox { .. } => unreachable!(),
            };
            if let Some(anchor) = zoom_anchor {
                let pane_ratio = if prev_pane_zoom > 1e-6 {
                    target_zoom / prev_pane_zoom
                } else {
                    1.0
                };
                let safe_center = if pane.center.x.is_finite() && pane.center.y.is_finite() {
                    pane.center
                } else {
                    Vec2::ZERO
                };
                pane.center = anchor - (anchor - safe_center) * pane_ratio;
            } else {
                pane.center += pan_delta;
            }
            pane.zoom = target_zoom;
            touched.push(pane.pane_id);
        }
        touched
    }
}

/// 正交双源采样投影结果（同时覆盖 `zoom <= 1.0` 留边、放大、任意旋转与镜像）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrthoDualSourceProjection {
    /// 视口左上角到右下角映射到归一化图像纹理坐标系的 UV 矩形（含越界留边范围）。
    pub uv_rect: Rect,
    /// 归一化图像中心 UV 坐标（`(0.5, 0.5)` 为原图正中心）。
    pub center_uv: Vec2,
    /// 顺时针旋转弧度。
    pub rotation_rad: f32,
    /// 水平镜像标记。
    pub flip_x: bool,
    /// 垂直镜像标记。
    pub flip_y: bool,
    /// 有效缩放倍率（相对 `Contain` 适配基准）。
    pub effective_zoom: f32,
    /// 配套纹理控件应使用的对象拟合契约（恒为 [`unbound_widgets::ObjectFit::Fill`]）。
    ///
    /// `uv_rect` 已编码完整的等比 `Contain` 缩放与视口宽高比；若下游继续使用
    /// `ObjectFit::Contain` 会叠加二次等比缩放，导致 `zoom < 1.0` 时画面错位与缩放失真。
    pub recommended_object_fit: unbound_widgets::ObjectFit,
    /// 是否需要开启 GPU 透明边界采样（`IMAGE_FLAG_TRANSPARENT_BORDER`）。
    ///
    /// 当 `uv_rect` 任一边界超出 `[0.0, 1.0]`（例如 `zoom < 1.0` 或平移出画）时为 `true`，
    /// 防止采样器 `ClampToEdge` 将边缘像素拉伸涂抹到留白区。
    pub transparent_border_uv: bool,
    /// 未旋转图像 `[0, 1]` 有效内容映射到视口局部像素坐标系中的矩形。
    pub content_rect_in_viewport: Rect,
}

impl OrthoDualSourceProjection {
    /// 判断当前投影是否存在超出 `[0.0, 1.0]` 纹理范围的留边区域。
    #[must_use]
    pub fn has_oob_margin(&self) -> bool {
        const EPS: f32 = 1e-4;
        self.uv_rect.origin.x < -EPS
            || self.uv_rect.origin.y < -EPS
            || self.uv_rect.max().x > 1.0 + EPS
            || self.uv_rect.max().y > 1.0 + EPS
    }

    /// 将正交双源 UV、透明边界与 `ObjectFit::Fill` 契约一次性写入 [`crate::ExternalTextureDesc`]。
    #[must_use]
    pub fn apply_to_external_texture(
        &self,
        mut desc: crate::ExternalTextureDesc,
    ) -> crate::ExternalTextureDesc {
        desc.fit = self.recommended_object_fit;
        desc.sample_uv = Some(self.uv_rect);
        desc.transparent_border_uv = self.transparent_border_uv;
        desc.rotation = self.rotation_rad;
        desc.flip_x = self.flip_x;
        desc.flip_y = self.flip_y;
        desc
    }
}

/// 按规范正交视图逆矩阵求解任意缩放（含 `zoom <= 1.0` 留边）、旋转与镜像下的纹理采样投影。
///
/// - 当 `zoom < 1.0` 时，`uv_rect` 宽高大于 `1.0` 且以图像中心对称展开（不再错误回退 `None`）；
/// - `center` 表示图像在视口内的屏幕空间平移偏移（像素/逻辑单位），经正交逆矩阵换算回图像局部偏移；
/// - 保证双源 A/B 在同一视口坐标下共享一致的正交逆投影语义。
#[must_use]
pub fn compute_ortho_dual_source_uv(
    zoom: f32,
    center: Vec2,
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
    viewport_size: [f32; 2],
    image_size: [f32; 2],
) -> OrthoDualSourceProjection {
    let effective_zoom = clamp_sync_zoom(zoom);
    let rot_deg = if rotation_deg.is_finite() {
        rotation_deg
    } else {
        0.0
    };
    let vw = viewport_size[0].max(1.0);
    let vh = viewport_size[1].max(1.0);
    let iw = image_size[0].max(1.0);
    let ih = image_size[1].max(1.0);

    // 基准 Contain 缩放倍率，使 1.0x 严格等比完整适配视口。
    let fit_scale = (vw / iw).min(vh / ih).max(1e-6);
    let pixel_scale = (fit_scale * effective_zoom).max(1e-6);

    let safe_center = if center.x.is_finite() && center.y.is_finite() {
        center
    } else {
        Vec2::ZERO
    };
    // 屏幕平移增量通过正交逆矩阵映射到图像局部像素空间。
    let local_shift = apply_ortho_view_inverse(safe_center, rot_deg, flip_x, flip_y);
    let center_uv = Vec2::new(
        0.5 - local_shift.x / (iw * pixel_scale),
        0.5 - local_shift.y / (ih * pixel_scale),
    );

    // 视口在图像局部空间的覆盖跨度（未截断，zoom < 1.0 时跨度 > 1.0 表示合法留边）。
    let uv_w = vw / (iw * pixel_scale);
    let uv_h = vh / (ih * pixel_scale);
    let uv_rect = Rect::new(
        center_uv.x - uv_w * 0.5,
        center_uv.y - uv_h * 0.5,
        uv_w,
        uv_h,
    );
    const EPS: f32 = 1e-4;
    let transparent_border_uv = uv_rect.origin.x < -EPS
        || uv_rect.origin.y < -EPS
        || uv_rect.max().x > 1.0 + EPS
        || uv_rect.max().y > 1.0 + EPS;
    let content_w = iw * pixel_scale;
    let content_h = ih * pixel_scale;
    let content_rect_in_viewport = Rect::new(
        vw * 0.5 + safe_center.x - content_w * 0.5,
        vh * 0.5 + safe_center.y - content_h * 0.5,
        content_w,
        content_h,
    );

    OrthoDualSourceProjection {
        uv_rect,
        center_uv,
        rotation_rad: rot_deg.to_radians(),
        flip_x,
        flip_y,
        effective_zoom,
        recommended_object_fit: unbound_widgets::ObjectFit::Fill,
        transparent_border_uv,
        content_rect_in_viewport,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_group_snap_to_focus_and_alt_break_lock() {
        let mut panes = vec![
            SyncedPaneCamera {
                pane_id: 1,
                zoom: 3.0,
                center: Vec2::new(12.0, -8.0),
                ..SyncedPaneCamera::new(1)
            },
            SyncedPaneCamera::new(2),
        ];
        let mut group = CameraSyncGroup::new(CameraSyncMode::Independent);
        group.set_mode(CameraSyncMode::Synced, Some(1), &mut panes);
        assert!((panes[1].zoom - 3.0).abs() < 1e-5);
        assert_eq!(panes[1].center, Vec2::new(12.0, -8.0));

        // Alt 临时破锁：仅修改触发窗格 1。
        let touched = group.apply_input(
            1,
            StageCameraInput::ZoomBy { factor: 2.0 },
            true,
            &mut panes,
        );
        assert_eq!(touched, vec![1]);
        assert!((panes[0].zoom - 6.0).abs() < 1e-5);
        assert!((panes[1].zoom - 3.0).abs() < 1e-5);

        // 正常联动广播两窗格。
        let touched_all = group.apply_input(
            1,
            StageCameraInput::PanBy {
                delta: Vec2::new(4.0, 5.0),
            },
            false,
            &mut panes,
        );
        assert_eq!(touched_all, vec![1, 2]);
        assert_eq!(panes[0].center, Vec2::new(16.0, -3.0));
        assert_eq!(panes[1].center, Vec2::new(16.0, -3.0));
    }

    #[test]
    fn reserved_alt_shortcuts_are_never_hijacked() {
        assert!(is_reserved_global_alt_shortcut(true, 'i'));
        assert!(is_reserved_global_alt_shortcut(true, 'N'));
        assert!(is_reserved_global_alt_shortcut(true, '0'));
        assert!(!is_reserved_global_alt_shortcut(true, 'z'));
        assert!(!is_reserved_global_alt_shortcut(false, 'i'));
    }

    #[test]
    fn overview_detail_locks_overview_and_reverse_pans_detail() {
        let mut panes = vec![SyncedPaneCamera::new(10), SyncedPaneCamera::new(20)];
        let mut group = CameraSyncGroup::default();
        group.set_overview_detail(10, 20);

        // 对全览窗格缩放应被忽略。
        let ignored = group.apply_input(
            10,
            StageCameraInput::ZoomBy { factor: 2.0 },
            false,
            &mut panes,
        );
        assert!(ignored.is_empty());
        assert!((panes[0].zoom - 1.0).abs() < 1e-5);

        // 拖动红框应反向平移细节窗格。
        let moved = group.apply_input(
            10,
            StageCameraInput::DragOverviewRedBox {
                red_box_delta: Vec2::new(10.0, -6.0),
                detail_scale_factor: 2.0,
            },
            false,
            &mut panes,
        );
        assert_eq!(moved, vec![20]);
        assert_eq!(panes[1].center, Vec2::new(-20.0, 12.0));
    }

    #[test]
    fn ortho_dual_source_uv_supports_zoom_below_one_and_rotation() {
        // 缩小至 0.5x 时，UV 矩形宽度应扩大为 2.0 且围绕 0.5 对称（含合法留边）。
        let proj = compute_ortho_dual_source_uv(
            0.5,
            Vec2::ZERO,
            0.0,
            false,
            false,
            [800.0, 800.0],
            [800.0, 800.0],
        );
        assert!((proj.uv_rect.size.x - 2.0).abs() < 1e-4);
        assert!((proj.uv_rect.size.y - 2.0).abs() < 1e-4);
        assert!((proj.uv_rect.origin.x - (-0.5)).abs() < 1e-4);
        assert!((proj.uv_rect.origin.y - (-0.5)).abs() < 1e-4);

        // 顺时针旋转 90° 后，屏幕向右平移应映射到图像局部向上平移。
        let rot_proj = compute_ortho_dual_source_uv(
            2.0,
            Vec2::new(160.0, 0.0),
            90.0,
            false,
            false,
            [800.0, 800.0],
            [800.0, 800.0],
        );
        assert!((rot_proj.center_uv.x - 0.5).abs() < 1e-4);
        assert!((rot_proj.center_uv.y - 0.6).abs() < 1e-4);
        assert_eq!(
            proj.recommended_object_fit,
            unbound_widgets::ObjectFit::Fill
        );
        assert!(proj.transparent_border_uv);
        assert!(proj.has_oob_margin());
        assert!((proj.content_rect_in_viewport.size.x - 400.0).abs() < 1e-3);
        assert!((proj.content_rect_in_viewport.origin.x - 200.0).abs() < 1e-3);
    }

    #[test]
    fn anchor_zoom_pins_texel_under_pointer_across_rotations_and_flips() {
        let viewport = Rect::new(100.0, 50.0, 800.0, 600.0);
        let image_size = [1600.0, 900.0];
        let pointer = Vec2::new(660.0, 210.0);

        // 采样屏幕点映射到图像 UV 的辅助函数（与正交逆投影一致）。
        let sample_uv_at_pointer = |cam: &SyncedPaneCamera| -> Vec2 {
            let proj = compute_ortho_dual_source_uv(
                cam.zoom,
                cam.center,
                cam.rotation_deg,
                cam.flip_x,
                cam.flip_y,
                [viewport.size.x, viewport.size.y],
                image_size,
            );
            let local = pointer - viewport.center();
            let fit = (viewport.size.x / image_size[0])
                .min(viewport.size.y / image_size[1])
                .max(1e-6);
            let inv = apply_ortho_view_inverse(local, cam.rotation_deg, cam.flip_x, cam.flip_y);
            let scale = fit * proj.effective_zoom;
            Vec2::new(
                proj.center_uv.x + inv.x / (image_size[0] * scale),
                proj.center_uv.y + inv.y / (image_size[1] * scale),
            )
        };

        for &(rot, fx, fy) in &[
            (0.0, false, false),
            (90.0, false, false),
            (180.0, true, false),
            (270.0, true, true),
            (37.5, false, true),
        ] {
            let mut cam = SyncedPaneCamera {
                pane_id: 1,
                zoom: 1.5,
                center: Vec2::new(24.0, -18.0),
                rotation_deg: rot,
                flip_x: fx,
                flip_y: fy,
            };
            let before = sample_uv_at_pointer(&cam);
            cam.zoom_at(2.25, pointer, viewport);
            let after_in = sample_uv_at_pointer(&cam);
            assert!(
                (before.x - after_in.x).abs() < 1e-4 && (before.y - after_in.y).abs() < 1e-4,
                "zoom in shifted texel at rot={rot} fx={fx} fy={fy}: before={before:?} after={after_in:?}"
            );
            cam.zoom_at(0.3, pointer, viewport);
            let after_out = sample_uv_at_pointer(&cam);
            assert!(
                (before.x - after_out.x).abs() < 1e-4 && (before.y - after_out.y).abs() < 1e-4,
                "zoom out shifted texel at rot={rot} fx={fx} fy={fy}: before={before:?} after={after_out:?}"
            );
        }
    }

    #[test]
    fn n_pane_sync_group_broadcasts_anchor_zoom_to_all_nine_panes() {
        let mut panes: Vec<SyncedPaneCamera> = (1..=9).map(SyncedPaneCamera::new).collect();
        let group = CameraSyncGroup::new(CameraSyncMode::Synced);
        let viewport = Rect::new(0.0, 0.0, 400.0, 400.0);
        let pointer = Vec2::new(300.0, 150.0);

        let touched = group.zoom_at(5, 2.0, pointer, viewport, false, &mut panes);
        assert_eq!(touched.len(), 9);
        for pane in &panes {
            assert!((pane.zoom - 2.0).abs() < 1e-5);
            assert!((pane.center.x - (-100.0)).abs() < 1e-4);
            assert!((pane.center.y - 50.0).abs() < 1e-4);
        }
    }
}
