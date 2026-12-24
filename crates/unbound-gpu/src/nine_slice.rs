//! 9-slice（九宫格）GPU 图元批发射与布局展开。
//!
//! 复用 `unbound-gpu` 现有 64B [`GpuPrimitiveInstance`]（[`PrimType::Image`]）与
//! 48B [`GpuPayload`]（[`GpuPayload::image_sampled`]）内存协议，将九宫格边框/底板
//! 零拷贝合批到既有 Bindless `u_atlas_rgba` Uber 渲染管线中，不新增额外着色器变体
//! 也不打断同图集绘制合批。

#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::Rect;

use crate::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance,
    ImageChannelMask, PrimType,
};

/// 单轴平铺模式允许生成的最大切片数上限（防止极端微小中心尺寸触发内存暴涨）。
pub const MAX_NINE_SLICE_TILES_PER_AXIS: usize = 256;

/// 9-slice 四边源纹理切片边距（纹素）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct NineSliceInsets {
    /// 左边距（源纹理纹素）。
    pub left: f32,
    /// 上边距（源纹理纹素）。
    pub top: f32,
    /// 右边距（源纹理纹素）。
    pub right: f32,
    /// 下边距（源纹理纹素）。
    pub bottom: f32,
}

impl NineSliceInsets {
    /// 全零边距。
    pub const ZERO: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    /// 以四边各自边距构造。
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

    /// 以四边一致的统一边距构造。
    #[inline]
    #[must_use]
    pub const fn uniform(value: f32) -> Self {
        Self::new(value, value, value, value)
    }

    /// 以水平与垂直对称边距构造。
    #[inline]
    #[must_use]
    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self::new(horizontal, vertical, horizontal, vertical)
    }

    /// 清洗非法数值（非有限或负值归零）。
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

/// 9-slice 边缘与中心区填充模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NineSliceFillMode {
    /// 拉伸模式。
    #[default]
    Stretch,
    /// 平铺模式（尾部按比例裁剪子区域 UV，兼容图集子纹理）。
    Tile,
}

/// 九宫格中单个切片的角色标识。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NineSlicePatchRole {
    /// 左上角。
    TopLeft,
    /// 上边（仅水平拉伸/平铺）。
    Top,
    /// 右上角。
    TopRight,
    /// 左边（仅垂直拉伸/平铺）。
    Left,
    /// 中心区。
    Center,
    /// 右边（仅垂直拉伸/平铺）。
    Right,
    /// 左下角。
    BottomLeft,
    /// 下边（仅水平拉伸/平铺）。
    Bottom,
    /// 右下角。
    BottomRight,
}

impl NineSlicePatchRole {
    /// 是否属于四个固定角区。
    #[inline]
    #[must_use]
    pub const fn is_corner(self) -> bool {
        matches!(
            self,
            Self::TopLeft | Self::TopRight | Self::BottomLeft | Self::BottomRight
        )
    }
}

/// 单个九宫格切片的几何与 UV 输出。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NineSlicePatch {
    /// 切片角色。
    pub role: NineSlicePatchRole,
    /// 目标坐标系包围盒。
    pub bounds: Rect,
    /// 归一化纹理 UV `[u0, v0, u1, v1]`。
    pub uv: [f32; 4],
}

/// GPU 侧 9-slice（九宫格）渲染原语描述符。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NineSlice {
    /// 源精灵或纹理的像素尺寸 `[width, height]`。
    pub source_size: [f32; 2],
    /// 源精灵在纹理或 `AtlasSet` 图集页中的归一化 UV `[u0, v0, u1, v1]`。
    pub source_uv: [f32; 4],
    /// 四边源纹理切片边距（纹素）。
    pub insets: NineSliceInsets,
    /// 中心区填充模式。
    pub center_mode: NineSliceFillMode,
    /// 上下边填充模式。
    pub edge_x_mode: NineSliceFillMode,
    /// 左右边填充模式。
    pub edge_y_mode: NineSliceFillMode,
    /// 边角缩放保真倍率（默认 `1.0`）。
    pub scale: f32,
    /// 是否绘制中心区。
    pub draw_center: bool,
}

impl NineSlice {
    /// 使用完整纹理 UV `[0.0, 0.0, 1.0, 1.0]` 构造九宫格原语。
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

    /// 绑定图集子区域归一化 UV `[u0, v0, u1, v1]`。
    #[inline]
    #[must_use]
    pub const fn with_source_uv(mut self, source_uv: [f32; 4]) -> Self {
        self.source_uv = source_uv;
        self
    }

    /// 设置中心区填充模式。
    #[inline]
    #[must_use]
    pub const fn with_center_mode(mut self, mode: NineSliceFillMode) -> Self {
        self.center_mode = mode;
        self
    }

    /// 分别设置上下边缘（水平）与左右边缘（垂直）的填充模式。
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

    /// 设置边角缩放保真倍率。
    #[inline]
    #[must_use]
    pub const fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// 设置是否绘制中心区。
    #[inline]
    #[must_use]
    pub const fn with_draw_center(mut self, draw_center: bool) -> Self {
        self.draw_center = draw_center;
        self
    }

    /// 展开九宫格在目标矩形 `target` 内的全部有效切片。
    #[must_use]
    pub fn layout_patches(&self, target: Rect) -> Vec<NineSlicePatch> {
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

        let us = [
            (su0, su0 + (src_l / src_w) * du),
            (su0 + (src_l / src_w) * du, su1 - (src_r / src_w) * du),
            (su1 - (src_r / src_w) * du, su1),
        ];
        let vs = [
            (sv0, sv0 + (src_t / src_h) * dv),
            (sv0 + (src_t / src_h) * dv, sv1 - (src_b / src_h) * dv),
            (sv1 - (src_b / src_h) * dv, sv1),
        ];
        let xs = [(x0, x1), (x1, x2), (x2, x3)];
        let ys = [(y0, y1), (y1, y2), (y2, y3)];

        let tile_w = (src_w - src_l - src_r).max(0.0) * scale;
        let tile_h = (src_h - src_t - src_b).max(0.0) * scale;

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

        let mut patches = Vec::with_capacity(9);
        for row in 0..3 {
            let (ry0, ry1) = ys[row];
            let rh = ry1 - ry0;
            if rh <= 0.0 {
                continue;
            }
            let (rv0, rv1) = vs[row];
            for col in 0..3 {
                let role = roles[row][col];
                if role == NineSlicePatchRole::Center && !self.draw_center {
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
                    &mut patches,
                    role,
                    [rx0, ry0, rw, rh],
                    [ru0, rv0, ru1, rv1],
                    tile_x.then_some(tile_w),
                    tile_y.then_some(tile_h),
                );
            }
        }
        patches
    }

    /// 将当前九宫格直接发射为可提交至 `SceneUpload` 的 [`GpuPrimitiveInstance`] 与 [`GpuPayload`] 列表。
    ///
    /// 每个切片复用 [`PrimType::Image`]，并将 Bindless 图集层号写入 `border_token_or_tex`，
    /// 将归一化子区域 UV 写入 `extra_payload_idx` 指向的 [`GpuPayload`]。
    #[must_use]
    pub fn emit_gpu_primitives(
        &self,
        target: Rect,
        params: NineSliceEmitParams,
    ) -> (Vec<GpuPrimitiveInstance>, Vec<GpuPayload>) {
        let patches = self.layout_patches(target);
        let mut primitives = Vec::with_capacity(patches.len());
        let mut payloads = Vec::with_capacity(patches.len());
        let packed_type = GpuPrimitiveInstance::pack_type(PrimType::Image, params.blend, 0);
        let z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(params.z_order, params.opacity);

        for (idx, patch) in patches.into_iter().enumerate() {
            let payload_idx = params.base_payload_idx.saturating_add(idx as u32);
            payloads.push(GpuPayload::image_sampled(
                [patch.uv[0], patch.uv[1]],
                [patch.uv[2], patch.uv[3]],
                ImageChannelMask::Rgba,
                true,
                params.filter,
                false,
            ));
            primitives.push(GpuPrimitiveInstance {
                chunk_id: [0, 0],
                local_pos: [patch.bounds.origin.x, patch.bounds.origin.y],
                size: [patch.bounds.size.x, patch.bounds.size.y],
                corner_radii: [0; 4],
                border_width: 0,
                shadow_blur: 0,
                transform_idx: params.transform_idx,
                clip_idx: params.clip_idx,
                fill_token_or_uv: 0,
                border_token_or_tex: params.bindless_slot,
                prim_type_and_flags: packed_type,
                z_and_opacity,
                extra_payload_idx: payload_idx,
            });
        }

        (primitives, payloads)
    }
}

/// 九宫格发射为 GPU 图元时的渲染状态参数。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NineSliceEmitParams {
    /// 目标 Bindless RGBA 纹理/图集槽位（`0..48` 为 `AtlasSet::rgba` 内部页，`48..560` 为外部槽位）。
    pub bindless_slot: u32,
    /// `payloads` 数组中的起始偏移索引。
    pub base_payload_idx: u32,
    /// 变换表索引。
    pub transform_idx: u32,
    /// 裁剪节点索引（默认 [`CLIP_NONE`]）。
    pub clip_idx: u32,
    /// 16 位归一化深度序号。
    pub z_order: u16,
    /// 不透明度 `[0.0, 1.0]`。
    pub opacity: f32,
    /// 混合模式。
    pub blend: BlendMode,
    /// 采样过滤模式。
    pub filter: ExternalTextureFilter,
}

impl NineSliceEmitParams {
    /// 以指定 Bindless 槽位与起始载荷偏移构造默认发射参数。
    #[inline]
    #[must_use]
    pub const fn new(bindless_slot: u32, base_payload_idx: u32) -> Self {
        Self {
            bindless_slot,
            base_payload_idx,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            z_order: 0,
            opacity: 1.0,
            blend: BlendMode::Normal,
            filter: ExternalTextureFilter::Bilinear,
        }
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
    out: &mut Vec<NineSlicePatch>,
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

            out.push(NineSlicePatch {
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

    #[test]
    fn gpu_nine_slice_emits_batched_image_primitives_with_bindless_slot() {
        let ns = NineSlice::new([64.0, 64.0], NineSliceInsets::uniform(12.0))
            .with_source_uv([0.0, 0.0, 0.5, 0.5]);
        let params = NineSliceEmitParams::new(3, 100);
        let (prims, payloads) = ns.emit_gpu_primitives(Rect::new(20.0, 30.0, 200.0, 100.0), params);

        assert_eq!(prims.len(), 9);
        assert_eq!(payloads.len(), 9);
        assert_eq!(prims[0].size, [12.0, 12.0]);
        assert_eq!(prims[4].size, [176.0, 76.0]);
        for (i, prim) in prims.iter().enumerate() {
            assert_eq!(prim.prim_type(), PrimType::Image);
            assert_eq!(prim.border_token_or_tex, 3);
            assert_eq!(prim.extra_payload_idx, 100 + i as u32);
        }
        // 中心切片的 UV 应映射到源子区域 [0.0..0.5] 的中间段。
        assert!((payloads[4].p0[0] - (12.0 / 64.0) * 0.5).abs() <= 1e-5);
        assert!((payloads[4].p1[0] - (52.0 / 64.0) * 0.5).abs() <= 1e-5);
    }
}
