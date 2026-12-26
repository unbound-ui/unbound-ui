use serde::{Deserialize, Serialize};
use unbound_math::{Rect, Vec2};

use crate::canvas_camera::apply_ortho_view_inverse;

pub const DEFAULT_MIN_SYNC_ZOOM: f32 = 0.05;
pub const DEFAULT_MAX_SYNC_ZOOM: f32 = 64.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CameraSyncMode {
    Synced,
    #[default]
    Independent,
    OverviewDetail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SyncScaleSpace {
    #[default]
    NormalizedFit,
    PhysicalOneToOne,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StageCameraInput {
    ZoomBy {
        factor: f32,
    },
    ZoomAt {
        factor: f32,
        anchor_offset: Vec2,
    },
    SetZoom {
        zoom: f32,
    },
    PanBy {
        delta: Vec2,
    },
    DragOverviewRedBox {
        red_box_delta: Vec2,
        detail_scale_factor: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncedPaneCamera {
    pub pane_id: u64,
    pub zoom: f32,
    pub center: Vec2,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl SyncedPaneCamera {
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

    pub fn zoom_at(&mut self, factor: f32, pointer: Vec2, viewport_rect: Rect) -> f32 {
        self.zoom_at_offset(factor, anchor_offset_in_viewport(pointer, viewport_rect))
    }
}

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

#[inline]
#[must_use]
pub fn clamp_sync_zoom(zoom: f32) -> f32 {
    if !zoom.is_finite() {
        return 1.0;
    }
    zoom.clamp(DEFAULT_MIN_SYNC_ZOOM, DEFAULT_MAX_SYNC_ZOOM)
}

#[must_use]
pub fn is_reserved_global_alt_shortcut(alt_held: bool, key: char) -> bool {
    if !alt_held {
        return false;
    }
    matches!(key.to_ascii_lowercase(), 'i' | 'n' | '0')
}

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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CameraSyncGroup {
    pub mode: CameraSyncMode,
    pub scale_space: SyncScaleSpace,
    pub overview_pane_id: Option<u64>,
    pub detail_pane_id: Option<u64>,
}

impl CameraSyncGroup {
    #[must_use]
    pub const fn new(mode: CameraSyncMode) -> Self {
        Self {
            mode,
            scale_space: SyncScaleSpace::NormalizedFit,
            overview_pane_id: None,
            detail_pane_id: None,
        }
    }

    pub fn set_overview_detail(&mut self, overview_pane_id: u64, detail_pane_id: u64) {
        self.mode = CameraSyncMode::OverviewDetail;
        self.overview_pane_id = Some(overview_pane_id);
        self.detail_pane_id = Some(detail_pane_id);
    }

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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrthoDualSourceProjection {
    pub uv_rect: Rect,
    pub center_uv: Vec2,
    pub rotation_rad: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub effective_zoom: f32,
    pub recommended_object_fit: unbound_widgets::ObjectFit,
    pub transparent_border_uv: bool,
    pub content_rect_in_viewport: Rect,
}

impl OrthoDualSourceProjection {
    #[must_use]
    pub fn has_oob_margin(&self) -> bool {
        const EPS: f32 = 1e-4;
        self.uv_rect.origin.x < -EPS
            || self.uv_rect.origin.y < -EPS
            || self.uv_rect.max().x > 1.0 + EPS
            || self.uv_rect.max().y > 1.0 + EPS
    }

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

    let fit_scale = (vw / iw).min(vh / ih).max(1e-6);
    let pixel_scale = (fit_scale * effective_zoom).max(1e-6);

    let safe_center = if center.x.is_finite() && center.y.is_finite() {
        center
    } else {
        Vec2::ZERO
    };
    let local_shift = apply_ortho_view_inverse(safe_center, rot_deg, flip_x, flip_y);
    let center_uv = Vec2::new(
        0.5 - local_shift.x / (iw * pixel_scale),
        0.5 - local_shift.y / (ih * pixel_scale),
    );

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

        let touched = group.apply_input(
            1,
            StageCameraInput::ZoomBy { factor: 2.0 },
            true,
            &mut panes,
        );
        assert_eq!(touched, vec![1]);
        assert!((panes[0].zoom - 6.0).abs() < 1e-5);
        assert!((panes[1].zoom - 3.0).abs() < 1e-5);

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

        let ignored = group.apply_input(
            10,
            StageCameraInput::ZoomBy { factor: 2.0 },
            false,
            &mut panes,
        );
        assert!(ignored.is_empty());
        assert!((panes[0].zoom - 1.0).abs() < 1e-5);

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
