#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::Rect;

pub const MAX_NINE_SLICE_TILES_PER_AXIS: usize = 256;

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct NineSliceInsets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl NineSliceInsets {
    pub const ZERO: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    #[inline]
    #[must_use]
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    #[inline]
    #[must_use]
    pub const fn uniform(value: f32) -> Self {
        Self::new(value, value, value, value)
    }

    #[inline]
    #[must_use]
    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self::new(horizontal, vertical, horizontal, vertical)
    }

    #[inline]
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            left: sanitize_non_negative(self.left),
            top: sanitize_non_negative(self.top),
            right: sanitize_non_negative(self.right),
            bottom: sanitize_non_negative(self.bottom),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NineSliceFillMode {
    #[default]
    Stretch,
    Tile,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NineSlicePatchRole {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl NineSlicePatchRole {
    #[inline]
    #[must_use]
    pub const fn is_corner(self) -> bool {
        matches!(
            self,
            Self::TopLeft | Self::TopRight | Self::BottomLeft | Self::BottomRight
        )
    }

    #[inline]
    #[must_use]
    pub const fn is_edge(self) -> bool {
        matches!(self, Self::Top | Self::Bottom | Self::Left | Self::Right)
    }

    #[inline]
    #[must_use]
    pub const fn is_center(self) -> bool {
        matches!(self, Self::Center)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NineSliceQuad {
    pub role: NineSlicePatchRole,
    pub bounds: Rect,
    pub uv: [f32; 4],
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NineSliceVertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NineSliceMesh {
    pub vertices: Vec<NineSliceVertex>,
    pub indices: Vec<u32>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NineSlice {
    pub source_size: [f32; 2],
    pub source_uv: [f32; 4],
    pub insets: NineSliceInsets,
    pub center_mode: NineSliceFillMode,
    pub edge_x_mode: NineSliceFillMode,
    pub edge_y_mode: NineSliceFillMode,
    pub scale: f32,
    pub draw_center: bool,
}

impl NineSlice {
    #[inline]
    #[must_use]
    pub const fn new(source_size: [f32; 2], insets: NineSliceInsets) -> Self {
        Self {
            source_size,
            source_uv: [0.0, 0.0, 1.0, 1.0],
            insets,
            center_mode: NineSliceFillMode::Stretch,
            edge_x_mode: NineSliceFillMode::Stretch,
            edge_y_mode: NineSliceFillMode::Stretch,
            scale: 1.0,
            draw_center: true,
        }
    }

    #[inline]
    #[must_use]
    pub const fn with_source_uv(mut self, source_uv: [f32; 4]) -> Self {
        self.source_uv = source_uv;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_center_mode(mut self, mode: NineSliceFillMode) -> Self {
        self.center_mode = mode;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_edge_modes(
        mut self,
        edge_x_mode: NineSliceFillMode,
        edge_y_mode: NineSliceFillMode,
    ) -> Self {
        self.edge_x_mode = edge_x_mode;
        self.edge_y_mode = edge_y_mode;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_fill_mode(mut self, mode: NineSliceFillMode) -> Self {
        self.center_mode = mode;
        self.edge_x_mode = mode;
        self.edge_y_mode = mode;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_draw_center(mut self, draw_center: bool) -> Self {
        self.draw_center = draw_center;
        self
    }

    #[must_use]
    pub fn layout_quads(&self, target: Rect) -> Vec<NineSliceQuad> {
        let src_w = self.source_size[0];
        let src_h = self.source_size[1];
        let dst_w = target.size.x;
        let dst_h = target.size.y;
        if !src_w.is_finite()
            || !src_h.is_finite()
            || !dst_w.is_finite()
            || !dst_h.is_finite()
            || !target.origin.x.is_finite()
            || !target.origin.y.is_finite()
            || src_w <= 0.0
            || src_h <= 0.0
            || dst_w <= 0.0
            || dst_h <= 0.0
        {
            return Vec::new();
        }

        let scale = if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        };

        let insets = self.insets.sanitized();
        let (src_l, src_r) = clamp_pair_to_span(insets.left, insets.right, src_w);
        let (src_t, src_b) = clamp_pair_to_span(insets.top, insets.bottom, src_h);

        let (dst_l, dst_r) = clamp_pair_to_span(src_l * scale, src_r * scale, dst_w);
        let (dst_t, dst_b) = clamp_pair_to_span(src_t * scale, src_b * scale, dst_h);

        let x0 = target.origin.x;
        let x1 = x0 + dst_l;
        let x2 = x0 + dst_w - dst_r;
        let x3 = x0 + dst_w;

        let y0 = target.origin.y;
        let y1 = y0 + dst_t;
        let y2 = y0 + dst_h - dst_b;
        let y3 = y0 + dst_h;

        let [su0, sv0, su1, sv1] = self.source_uv;
        let du = su1 - su0;
        let dv = sv1 - sv0;

        let u0 = su0;
        let u1 = su0 + (src_l / src_w) * du;
        let u2 = su1 - (src_r / src_w) * du;
        let u3 = su1;

        let v0 = sv0;
        let v1 = sv0 + (src_t / src_h) * dv;
        let v2 = sv1 - (src_b / src_h) * dv;
        let v3 = sv1;

        let tile_w = (src_w - src_l - src_r).max(0.0) * scale;
        let tile_h = (src_h - src_t - src_b).max(0.0) * scale;

        let xs = [(x0, x1), (x1, x2), (x2, x3)];
        let ys = [(y0, y1), (y1, y2), (y2, y3)];
        let us = [(u0, u1), (u1, u2), (u2, u3)];
        let vs = [(v0, v1), (v1, v2), (v2, v3)];

        let roles = [
            [
                NineSlicePatchRole::TopLeft,
                NineSlicePatchRole::Top,
                NineSlicePatchRole::TopRight,
            ],
            [
                NineSlicePatchRole::Left,
                NineSlicePatchRole::Center,
                NineSlicePatchRole::Right,
            ],
            [
                NineSlicePatchRole::BottomLeft,
                NineSlicePatchRole::Bottom,
                NineSlicePatchRole::BottomRight,
            ],
        ];

        let mut quads = Vec::with_capacity(9);

        for row in 0..3 {
            let (ry0, ry1) = ys[row];
            let rh = ry1 - ry0;
            if rh <= 0.0 {
                continue;
            }
            let (rv0, rv1) = vs[row];
            for col in 0..3 {
                let role = roles[row][col];
                if role.is_center() && !self.draw_center {
                    continue;
                }
                let (rx0, rx1) = xs[col];
                let rw = rx1 - rx0;
                if rw <= 0.0 {
                    continue;
                }
                let (ru0, ru1) = us[col];

                let tile_x = match (row, col) {
                    (0 | 2, 1) => self.edge_x_mode == NineSliceFillMode::Tile,
                    (1, 1) => self.center_mode == NineSliceFillMode::Tile,
                    _ => false,
                };
                let tile_y = match (row, col) {
                    (1, 0 | 2) => self.edge_y_mode == NineSliceFillMode::Tile,
                    (1, 1) => self.center_mode == NineSliceFillMode::Tile,
                    _ => false,
                };

                emit_patch(
                    &mut quads,
                    role,
                    [rx0, ry0, rw, rh],
                    [ru0, rv0, ru1, rv1],
                    tile_x.then_some(tile_w),
                    tile_y.then_some(tile_h),
                );
            }
        }

        quads
    }

    #[must_use]
    pub fn build_mesh(&self, target: Rect) -> NineSliceMesh {
        let quads = self.layout_quads(target);
        let mut vertices = Vec::with_capacity(quads.len() * 4);
        let mut indices = Vec::with_capacity(quads.len() * 6);

        for quad in quads {
            let base = vertices.len() as u32;
            let x0 = quad.bounds.origin.x;
            let y0 = quad.bounds.origin.y;
            let x1 = x0 + quad.bounds.size.x;
            let y1 = y0 + quad.bounds.size.y;
            let [u0, v0, u1, v1] = quad.uv;

            vertices.push(NineSliceVertex {
                position: [x0, y0],
                uv: [u0, v0],
            });
            vertices.push(NineSliceVertex {
                position: [x1, y0],
                uv: [u1, v0],
            });
            vertices.push(NineSliceVertex {
                position: [x1, y1],
                uv: [u1, v1],
            });
            vertices.push(NineSliceVertex {
                position: [x0, y1],
                uv: [u0, v1],
            });

            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }

        NineSliceMesh { vertices, indices }
    }
}

#[inline]
fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn clamp_pair_to_span(a: f32, b: f32, span: f32) -> (f32, f32) {
    let sum = a + b;
    if sum <= span || sum <= 0.0 {
        (a, b)
    } else {
        let ratio = span / sum;
        (a * ratio, b * ratio)
    }
}

fn emit_patch(
    out: &mut Vec<NineSliceQuad>,
    role: NineSlicePatchRole,
    rect: [f32; 4],
    uv: [f32; 4],
    tile_w: Option<f32>,
    tile_h: Option<f32>,
) {
    let [x, y, w, h] = rect;
    let [u0, v0, u1, v1] = uv;

    let step_x = tile_w
        .filter(|step| step.is_finite() && *step > 0.0)
        .unwrap_or(w);
    let step_y = tile_h
        .filter(|step| step.is_finite() && *step > 0.0)
        .unwrap_or(h);

    let count_x = ((w / step_x).ceil() as usize).clamp(1, MAX_NINE_SLICE_TILES_PER_AXIS);
    let count_y = ((h / step_y).ceil() as usize).clamp(1, MAX_NINE_SLICE_TILES_PER_AXIS);

    let eff_step_x = if tile_w.is_some() && count_x == MAX_NINE_SLICE_TILES_PER_AXIS {
        (w / count_x as f32).max(step_x)
    } else {
        step_x
    };
    let eff_step_y = if tile_h.is_some() && count_y == MAX_NINE_SLICE_TILES_PER_AXIS {
        (h / count_y as f32).max(step_y)
    } else {
        step_y
    };

    for ty in 0..count_y {
        let cur_y = y + ty as f32 * eff_step_y;
        let rem_h = (y + h - cur_y).max(0.0);
        if rem_h <= 0.0 {
            break;
        }
        let sub_h = rem_h.min(eff_step_y);
        let frac_v = (sub_h / eff_step_y).clamp(0.0, 1.0);
        let sub_v1 = v0 + (v1 - v0) * frac_v;

        for tx in 0..count_x {
            let cur_x = x + tx as f32 * eff_step_x;
            let rem_w = (x + w - cur_x).max(0.0);
            if rem_w <= 0.0 {
                break;
            }
            let sub_w = rem_w.min(eff_step_x);
            let frac_u = (sub_w / eff_step_x).clamp(0.0, 1.0);
            let sub_u1 = u0 + (u1 - u0) * frac_u;

            out.push(NineSliceQuad {
                role,
                bounds: Rect::new(cur_x, cur_y, sub_w, sub_h),
                uv: [u0, v0, sub_u1, sub_v1],
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() <= 1e-5
    }

    #[test]
    fn nine_slice_preserves_corners_and_scales_center_and_edges() {
        let ns = NineSlice::new([64.0, 64.0], NineSliceInsets::new(8.0, 10.0, 12.0, 6.0));
        let quads = ns.layout_quads(Rect::new(100.0, 50.0, 200.0, 120.0));
        assert_eq!(quads.len(), 9);

        let find = |role: NineSlicePatchRole| {
            quads
                .iter()
                .find(|q| q.role == role)
                .copied()
                .expect("expected patch role")
        };

        let tl = find(NineSlicePatchRole::TopLeft);
        assert_eq!(tl.bounds, Rect::new(100.0, 50.0, 8.0, 10.0));
        assert!(approx_eq(tl.uv[0], 0.0));
        assert!(approx_eq(tl.uv[1], 0.0));
        assert!(approx_eq(tl.uv[2], 8.0 / 64.0));
        assert!(approx_eq(tl.uv[3], 10.0 / 64.0));

        let tr = find(NineSlicePatchRole::TopRight);
        assert_eq!(tr.bounds, Rect::new(288.0, 50.0, 12.0, 10.0));
        assert!(approx_eq(tr.uv[0], 52.0 / 64.0));
        assert!(approx_eq(tr.uv[2], 1.0));

        let bl = find(NineSlicePatchRole::BottomLeft);
        assert_eq!(bl.bounds, Rect::new(100.0, 164.0, 8.0, 6.0));

        let br = find(NineSlicePatchRole::BottomRight);
        assert_eq!(br.bounds, Rect::new(288.0, 164.0, 12.0, 6.0));

        let top = find(NineSlicePatchRole::Top);
        assert_eq!(top.bounds, Rect::new(108.0, 50.0, 180.0, 10.0));
        let left = find(NineSlicePatchRole::Left);
        assert_eq!(left.bounds, Rect::new(100.0, 60.0, 8.0, 104.0));

        let center = find(NineSlicePatchRole::Center);
        assert_eq!(center.bounds, Rect::new(108.0, 60.0, 180.0, 104.0));
        assert!(approx_eq(center.uv[0], 8.0 / 64.0));
        assert!(approx_eq(center.uv[1], 10.0 / 64.0));
        assert!(approx_eq(center.uv[2], 52.0 / 64.0));
        assert!(approx_eq(center.uv[3], 58.0 / 64.0));
    }

    #[test]
    fn nine_slice_scale_factor_preserves_scaled_corner_fidelity() {
        let ns = NineSlice::new([64.0, 64.0], NineSliceInsets::uniform(8.0)).with_scale(2.0);
        let quads = ns.layout_quads(Rect::new(0.0, 0.0, 100.0, 80.0));
        assert_eq!(quads.len(), 9);
        assert_eq!(quads[0].bounds, Rect::new(0.0, 0.0, 16.0, 16.0));
        assert_eq!(quads[4].bounds, Rect::new(16.0, 16.0, 68.0, 48.0));
    }

    #[test]
    fn nine_slice_shrinks_corners_proportionally_when_target_is_smaller_than_insets() {
        let ns = NineSlice::new([64.0, 64.0], NineSliceInsets::new(20.0, 10.0, 20.0, 30.0));
        let quads = ns.layout_quads(Rect::new(0.0, 0.0, 20.0, 20.0));
        assert_eq!(quads.len(), 4);
        assert!(quads.iter().all(|q| q.role.is_corner()));
        assert_eq!(quads[0].bounds, Rect::new(0.0, 0.0, 10.0, 5.0));
        assert_eq!(quads[1].bounds, Rect::new(10.0, 0.0, 10.0, 5.0));
        assert_eq!(quads[2].bounds, Rect::new(0.0, 5.0, 10.0, 15.0));
        assert_eq!(quads[3].bounds, Rect::new(10.0, 5.0, 10.0, 15.0));
    }

    #[test]
    fn nine_slice_maps_atlas_subregion_uv_accurately() {
        let ns = NineSlice::new([64.0, 64.0], NineSliceInsets::uniform(16.0))
            .with_source_uv([0.25, 0.5, 0.75, 1.0]);
        let quads = ns.layout_quads(Rect::new(0.0, 0.0, 128.0, 128.0));
        let center = quads
            .iter()
            .find(|q| q.role == NineSlicePatchRole::Center)
            .expect("center quad");
        assert!(approx_eq(center.uv[0], 0.375));
        assert!(approx_eq(center.uv[1], 0.625));
        assert!(approx_eq(center.uv[2], 0.625));
        assert!(approx_eq(center.uv[3], 0.875));
    }

    #[test]
    fn nine_slice_tile_mode_emits_exact_tiled_subquads_with_clipped_remainder_uv() {
        let ns = NineSlice::new([32.0, 32.0], NineSliceInsets::uniform(8.0))
            .with_center_mode(NineSliceFillMode::Tile);
        let quads = ns.layout_quads(Rect::new(0.0, 0.0, 64.0, 56.0));
        let center_quads: Vec<_> = quads.iter().filter(|q| q.role.is_center()).collect();
        assert_eq!(center_quads.len(), 3 * 3);

        let last = center_quads.last().expect("last center tile");
        assert_eq!(last.bounds, Rect::new(40.0, 40.0, 16.0, 8.0));
        assert!(approx_eq(last.uv[0], 0.25));
        assert!(approx_eq(last.uv[1], 0.25));
        assert!(approx_eq(last.uv[2], 0.75));
        assert!(approx_eq(last.uv[3], 0.5));
    }

    #[test]
    fn nine_slice_hollow_frame_omits_center_and_builds_valid_indexed_mesh() {
        let ns =
            NineSlice::new([64.0, 64.0], NineSliceInsets::uniform(8.0)).with_draw_center(false);
        let mesh = ns.build_mesh(Rect::new(10.0, 20.0, 100.0, 80.0));
        assert_eq!(mesh.vertices.len(), 32);
        assert_eq!(mesh.indices.len(), 48);
        assert!(
            mesh.indices
                .iter()
                .all(|&i| (i as usize) < mesh.vertices.len())
        );
    }

    #[test]
    fn nine_slice_rejects_empty_or_non_finite_targets() {
        let ns = NineSlice::new([64.0, 64.0], NineSliceInsets::uniform(8.0));
        assert!(ns.layout_quads(Rect::ZERO).is_empty());
        assert!(ns.layout_quads(Rect::new(0.0, 0.0, -10.0, 50.0)).is_empty());
        assert!(
            ns.layout_quads(Rect::new(f32::NAN, 0.0, 50.0, 50.0))
                .is_empty()
        );
    }
}
