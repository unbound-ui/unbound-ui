use unbound_gpu::data::{
    BlendMode, ExternalTextureFilter, GpuClipNode, GpuPayload, GpuPrimitiveInstance,
    ImageChannelMask, PrimFlags, PrimType, SubElement,
};
use unbound_gpu::{HdrInspectorParams, TextureAddressMode};
use unbound_math::{Affine2, Rect, Vec2};
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::primitive::instance;

pub const MAX_TILING_INSTANCES: usize = 4096;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TilingMode {
    #[default]
    None,
    FourWay,
    HorizontalTwoWay,
    VerticalTwoWay,
    Mirror,
    HorizontalTwoWayMirror,
    VerticalTwoWayMirror,
    HalfBrick,
}

impl TilingMode {
    #[inline]
    #[must_use]
    pub const fn repeats_x(self) -> bool {
        matches!(
            self,
            Self::FourWay
                | Self::HorizontalTwoWay
                | Self::Mirror
                | Self::HorizontalTwoWayMirror
                | Self::HalfBrick
        )
    }

    #[inline]
    #[must_use]
    pub const fn repeats_y(self) -> bool {
        matches!(
            self,
            Self::FourWay
                | Self::VerticalTwoWay
                | Self::Mirror
                | Self::VerticalTwoWayMirror
                | Self::HalfBrick
        )
    }

    #[inline]
    #[must_use]
    pub const fn mirrors_x(self) -> bool {
        matches!(self, Self::Mirror | Self::HorizontalTwoWayMirror)
    }

    #[inline]
    #[must_use]
    pub const fn mirrors_y(self) -> bool {
        matches!(self, Self::Mirror | Self::VerticalTwoWayMirror)
    }

    #[inline]
    #[must_use]
    pub const fn supports_hardware_repeat(self) -> bool {
        matches!(
            self,
            Self::FourWay | Self::HorizontalTwoWay | Self::VerticalTwoWay
        )
    }

    #[inline]
    #[must_use]
    pub const fn supports_hardware_mirror_repeat(self) -> bool {
        matches!(
            self,
            Self::Mirror | Self::HorizontalTwoWayMirror | Self::VerticalTwoWayMirror
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TilingBasis {
    pub origin_center: Vec2,
    pub axis_u: Vec2,
    pub axis_v: Vec2,
    pub tile_width: f32,
    pub tile_height: f32,
}

impl TilingBasis {
    #[must_use]
    pub fn from_rect_and_rotation(tile_rect: Rect, rotation_rad: f32) -> Self {
        let angle = if rotation_rad.is_finite() {
            rotation_rad
        } else {
            0.0
        };
        let (sin_a, cos_a) = angle.sin_cos();
        Self {
            origin_center: tile_rect.center(),
            axis_u: Vec2::new(cos_a, sin_a),
            axis_v: Vec2::new(-sin_a, cos_a),
            tile_width: tile_rect.width().max(0.0),
            tile_height: tile_rect.height().max(0.0),
        }
    }

    #[inline]
    #[must_use]
    pub fn step_u(self) -> Vec2 {
        self.axis_u * self.tile_width
    }

    #[inline]
    #[must_use]
    pub fn step_v(self) -> Vec2 {
        self.axis_v * self.tile_height
    }

    #[inline]
    #[must_use]
    pub fn tile_center(self, ix: i32, iy: i32) -> Vec2 {
        self.origin_center + self.step_u() * (ix as f32) + self.step_v() * (iy as f32)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TilingRange {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
}

impl TilingRange {
    pub const SINGLE: Self = Self {
        min_x: 0,
        max_x: 0,
        min_y: 0,
        max_y: 0,
    };

    #[inline]
    #[must_use]
    pub const fn count_x(self) -> usize {
        if self.max_x < self.min_x {
            0
        } else {
            (self.max_x as i64 - self.min_x as i64 + 1) as usize
        }
    }

    #[inline]
    #[must_use]
    pub const fn count_y(self) -> usize {
        if self.max_y < self.min_y {
            0
        } else {
            (self.max_y as i64 - self.min_y as i64 + 1) as usize
        }
    }

    #[inline]
    #[must_use]
    pub const fn total_tiles(self) -> usize {
        self.count_x().saturating_mul(self.count_y())
    }
}

#[must_use]
pub fn compute_tiling_range(basis: TilingBasis, viewport: Rect, mode: TilingMode) -> TilingRange {
    if mode == TilingMode::None
        || basis.tile_width <= 1e-4
        || basis.tile_height <= 1e-4
        || viewport.width() <= 0.0
        || viewport.height() <= 0.0
    {
        return TilingRange::SINGLE;
    }

    let corners = [
        Vec2::new(viewport.origin.x, viewport.origin.y),
        Vec2::new(viewport.origin.x + viewport.width(), viewport.origin.y),
        Vec2::new(viewport.origin.x, viewport.origin.y + viewport.height()),
        Vec2::new(
            viewport.origin.x + viewport.width(),
            viewport.origin.y + viewport.height(),
        ),
    ];

    let mut min_u = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;

    for corner in corners {
        let delta = corner - basis.origin_center;
        let su = (delta.x * basis.axis_u.x + delta.y * basis.axis_u.y) / basis.tile_width;
        let sv = (delta.x * basis.axis_v.x + delta.y * basis.axis_v.y) / basis.tile_height;
        min_u = min_u.min(su);
        max_u = max_u.max(su);
        min_v = min_v.min(sv);
        max_v = max_v.max(sv);
    }

    let (min_x, max_x) = if mode.repeats_x() {
        let extra_left = if mode == TilingMode::HalfBrick {
            1.0
        } else {
            0.5
        };
        (
            (min_u - extra_left).floor() as i32,
            (max_u + 0.5).ceil() as i32,
        )
    } else {
        (0, 0)
    };
    let (min_y, max_y) = if mode.repeats_y() {
        ((min_v - 0.5).floor() as i32, (max_v + 0.5).ceil() as i32)
    } else {
        (0, 0)
    };

    TilingRange {
        min_x,
        max_x,
        min_y,
        max_y,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TiledImageDesc {
    pub tile_rect: Rect,
    pub viewport: Rect,
    pub texture_layer: u32,
    pub tiling_mode: TilingMode,
    pub address_mode: TextureAddressMode,
    pub rotation: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub sample_uv: Option<Rect>,
    pub tint: Token,
    pub channel_mask: ImageChannelMask,
    pub enable_alpha: bool,
    pub filter: ExternalTextureFilter,
    pub pre_rotated_cw90: bool,
    pub opacity: f32,
    pub z: u16,
    pub hdr_inspector: Option<HdrInspectorParams>,
}

impl Default for TiledImageDesc {
    fn default() -> Self {
        Self {
            tile_rect: Rect::ZERO,
            viewport: Rect::ZERO,
            texture_layer: 0,
            tiling_mode: TilingMode::None,
            address_mode: TextureAddressMode::ClampToEdge,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            sample_uv: None,
            tint: Token::NONE,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            pre_rotated_cw90: false,
            opacity: 1.0,
            z: 690,
            hdr_inspector: None,
        }
    }
}

impl TiledImageDesc {
    #[must_use]
    pub const fn with_hdr_inspector(mut self, params: HdrInspectorParams) -> Self {
        self.hdr_inspector = Some(params);
        self
    }

    #[must_use]
    pub const fn hdr_inspector(mut self, params: Option<HdrInspectorParams>) -> Self {
        self.hdr_inspector = params;
        self
    }
}

#[must_use]
pub fn emit_tiled_image(desc: &TiledImageDesc) -> (WidgetOutput, Option<Affine2>) {
    if desc.tile_rect.width() <= 0.0
        || desc.tile_rect.height() <= 0.0
        || desc.viewport.width() <= 0.0
        || desc.viewport.height() <= 0.0
        || desc.opacity <= 0.0
    {
        return (WidgetOutput::default(), None);
    }

    let basis = TilingBasis::from_rect_and_rotation(desc.tile_rect, desc.rotation);
    let range = compute_tiling_range(basis, desc.viewport, desc.tiling_mode);
    let mut output = WidgetOutput::default();
    let clip_min = desc.viewport.min();
    let clip_max = desc.viewport.max();
    let clip_idx = output.push_clip(GpuClipNode::from_aabb([
        clip_min.x, clip_min.y, clip_max.x, clip_max.y,
    ]));

    let has_rotation = desc.rotation.abs() > 1e-6 && desc.rotation.is_finite();
    let supports_single_quad = (desc.address_mode == TextureAddressMode::Repeat
        && desc.tiling_mode.supports_hardware_repeat())
        || (desc.address_mode == TextureAddressMode::MirroredRepeat
            && desc.tiling_mode.supports_hardware_mirror_repeat());
    let opacity = desc.opacity.clamp(0.0, 1.0);
    let ext_inspector = desc.hdr_inspector.map(|hdr| {
        let idx = output.push_inspector_params(hdr.to_gpu_params());
        (idx, !hdr.source_srgb)
    });

    if supports_single_quad {
        let span_x = range.count_x() as f32;
        let span_y = range.count_y() as f32;
        let expanded_rect = Rect::new(
            desc.tile_rect.origin.x + (range.min_x as f32) * desc.tile_rect.width(),
            desc.tile_rect.origin.y + (range.min_y as f32) * desc.tile_rect.height(),
            span_x * desc.tile_rect.width(),
            span_y * desc.tile_rect.height(),
        );
        let (u0, u1) = if desc.flip_x {
            (1.0 - range.min_x as f32, -(range.max_x as f32))
        } else {
            (range.min_x as f32, range.max_x as f32 + 1.0)
        };
        let (v0, v1) = if desc.flip_y {
            (1.0 - range.min_y as f32, -(range.max_y as f32))
        } else {
            (range.min_y as f32, range.max_y as f32 + 1.0)
        };
        let uv = desc.sample_uv.unwrap_or(Rect::new(0.0, 0.0, 1.0, 1.0));
        let mut payload = GpuPayload::image_sampled(
            [uv.origin.x, uv.origin.y],
            [uv.origin.x + uv.width(), uv.origin.y + uv.height()],
            desc.channel_mask,
            desc.enable_alpha,
            desc.filter,
            false,
        )
        .with_image_address_mode(desc.address_mode)
        .with_image_rotate_ccw90(desc.pre_rotated_cw90)
        .with_image_subrect_tiling([u0, v0], [u1, v1]);
        if let Some((idx, linear_input)) = ext_inspector {
            payload = payload
                .with_image_linear_input(linear_input)
                .with_extended_inspector_idx(idx);
        }
        let mut prim = instance(
            expanded_rect,
            [0.0; 4],
            desc.tint,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Image,
            SubElement::Content,
            desc.z,
        );
        prim.border_token_or_tex = desc.texture_layer;
        prim.extra_payload_idx = 0;
        prim.clip_idx = clip_idx;
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, opacity);
        output.primitives.push(prim);
        output.payloads.push(payload);

        let local_tf = if has_rotation {
            Some(Affine2::around(
                desc.tile_rect.center(),
                Vec2::ONE,
                desc.rotation,
                Vec2::ZERO,
            ))
        } else {
            None
        };
        return (output, local_tf);
    }

    let uv = desc.sample_uv.unwrap_or(Rect::new(0.0, 0.0, 1.0, 1.0));
    let u_min = uv.origin.x;
    let u_max = uv.origin.x + uv.width();
    let v_min = uv.origin.y;
    let v_max = uv.origin.y + uv.height();

    let mirrors_x = desc.tiling_mode.mirrors_x();
    let mirrors_y = desc.tiling_mode.mirrors_y();
    let is_mirror = mirrors_x || mirrors_y;
    let is_half_brick = desc.tiling_mode == TilingMode::HalfBrick;

    if is_mirror {
        for fy in [false, true] {
            for fx in [false, true] {
                let (uv_flip_u, uv_flip_v) = if desc.pre_rotated_cw90 {
                    (fy, fx)
                } else {
                    (fx, fy)
                };
                let (pu0, pu1) = if uv_flip_u {
                    (u_max, u_min)
                } else {
                    (u_min, u_max)
                };
                let (pv0, pv1) = if uv_flip_v {
                    (v_max, v_min)
                } else {
                    (v_min, v_max)
                };
                let mut payload = GpuPayload::image_sampled(
                    [pu0, pv0],
                    [pu1, pv1],
                    desc.channel_mask,
                    desc.enable_alpha,
                    desc.filter,
                    false,
                )
                .with_image_rotate_ccw90(desc.pre_rotated_cw90);
                if let Some((idx, linear_input)) = ext_inspector {
                    payload = payload
                        .with_image_linear_input(linear_input)
                        .with_extended_inspector_idx(idx);
                }
                output.payloads.push(payload);
            }
        }
    } else {
        let (uv_flip_u, uv_flip_v) = if desc.pre_rotated_cw90 {
            (desc.flip_y, desc.flip_x)
        } else {
            (desc.flip_x, desc.flip_y)
        };
        let (u0, u1) = if uv_flip_u {
            (u_max, u_min)
        } else {
            (u_min, u_max)
        };
        let (v0, v1) = if uv_flip_v {
            (v_max, v_min)
        } else {
            (v_min, v_max)
        };
        let mut payload = GpuPayload::image_sampled(
            [u0, v0],
            [u1, v1],
            desc.channel_mask,
            desc.enable_alpha,
            desc.filter,
            false,
        )
        .with_image_rotate_ccw90(desc.pre_rotated_cw90);
        if let Some((idx, linear_input)) = ext_inspector {
            payload = payload
                .with_image_linear_input(linear_input)
                .with_extended_inspector_idx(idx);
        }
        output.payloads.push(payload);
    }

    let tile_type_flags = GpuPrimitiveInstance::pack_type(
        PrimType::Image,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Content, PrimFlags::NO_AA).bits(),
    );
    let capped = range.total_tiles().min(MAX_TILING_INSTANCES);
    output.primitives.reserve(capped);
    let mut emitted = 0usize;
    'outer: for iy in range.min_y..=range.max_y {
        let odd_y = iy.rem_euclid(2) == 1;
        let row_offset_x = if is_half_brick && odd_y {
            0.5 * desc.tile_rect.width()
        } else {
            0.0
        };
        for ix in range.min_x..=range.max_x {
            if emitted >= MAX_TILING_INSTANCES {
                break 'outer;
            }
            let tile_rect = Rect::new(
                desc.tile_rect.origin.x + (ix as f32) * desc.tile_rect.width() + row_offset_x,
                desc.tile_rect.origin.y + (iy as f32) * desc.tile_rect.height(),
                desc.tile_rect.width(),
                desc.tile_rect.height(),
            );
            let payload_idx = if is_mirror {
                let tile_flip_x = desc.flip_x ^ (mirrors_x && ix.rem_euclid(2) == 1);
                let tile_flip_y = desc.flip_y ^ (mirrors_y && odd_y);
                u32::from(tile_flip_x) | (u32::from(tile_flip_y) << 1)
            } else {
                0
            };
            let mut prim = instance(
                tile_rect,
                [0.0; 4],
                desc.tint,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Image,
                SubElement::Content,
                desc.z,
            );
            prim.prim_type_and_flags = tile_type_flags;
            prim.border_token_or_tex = desc.texture_layer;
            prim.extra_payload_idx = payload_idx;
            prim.clip_idx = clip_idx;
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, opacity);
            output.primitives.push(prim);
            emitted += 1;
        }
    }

    let local_tf = if has_rotation {
        Some(Affine2::around(
            desc.tile_rect.center(),
            Vec2::ONE,
            desc.rotation,
            Vec2::ZERO,
        ))
    } else {
        None
    };
    (output, local_tf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::FRAC_PI_4;

    #[test]
    fn tiling_basis_rotates_orthogonally_and_steps_accurately() {
        let tile = Rect::new(100.0, 100.0, 50.0, 25.0);
        let basis = TilingBasis::from_rect_and_rotation(tile, FRAC_PI_4);
        let dot = basis.axis_u.x * basis.axis_v.x + basis.axis_u.y * basis.axis_v.y;
        assert!(dot.abs() < 1e-5, "rotated axes must stay orthogonal");

        let c10 = basis.tile_center(1, 0);
        let expected_dx = 50.0 * FRAC_PI_4.cos();
        let expected_dy = 50.0 * FRAC_PI_4.sin();
        assert!((c10.x - (125.0 + expected_dx)).abs() < 1e-4);
        assert!((c10.y - (112.5 + expected_dy)).abs() < 1e-4);
    }

    #[test]
    fn computes_axis_specific_tiling_ranges_for_all_modes() {
        let tile = Rect::new(200.0, 150.0, 100.0, 100.0);
        let viewport = Rect::new(0.0, 0.0, 500.0, 400.0);
        let basis = TilingBasis::from_rect_and_rotation(tile, 0.0);

        let none = compute_tiling_range(basis, viewport, TilingMode::None);
        assert_eq!(none, TilingRange::SINGLE);

        let horiz = compute_tiling_range(basis, viewport, TilingMode::HorizontalTwoWay);
        assert!(horiz.min_x <= -2 && horiz.max_x >= 2);
        assert_eq!((horiz.min_y, horiz.max_y), (0, 0));

        let vert = compute_tiling_range(basis, viewport, TilingMode::VerticalTwoWay);
        assert_eq!((vert.min_x, vert.max_x), (0, 0));
        assert!(vert.min_y <= -1 && vert.max_y >= 2);

        let four = compute_tiling_range(basis, viewport, TilingMode::FourWay);
        assert!(four.count_x() >= 5 && four.count_y() >= 4);

        let mirror = compute_tiling_range(basis, viewport, TilingMode::Mirror);
        assert_eq!(mirror, four);

        let half_brick = compute_tiling_range(basis, viewport, TilingMode::HalfBrick);
        assert!(half_brick.min_x <= four.min_x);
        assert_eq!(half_brick.max_x, four.max_x);
        assert_eq!(
            (half_brick.min_y, half_brick.max_y),
            (four.min_y, four.max_y)
        );
    }

    #[test]
    fn repeat_mode_emits_single_seamless_quad_with_unclamped_uv_and_rotation() {
        let desc = TiledImageDesc {
            tile_rect: Rect::new(100.0, 100.0, 64.0, 64.0),
            viewport: Rect::new(0.0, 0.0, 320.0, 240.0),
            texture_layer: 52,
            tiling_mode: TilingMode::FourWay,
            address_mode: TextureAddressMode::Repeat,
            rotation: FRAC_PI_4,
            flip_x: false,
            flip_y: false,
            sample_uv: None,
            tint: Token::NONE,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            pre_rotated_cw90: false,
            opacity: 1.0,
            z: 690,
            hdr_inspector: None,
        };
        let (out, tf) = emit_tiled_image(&desc);
        assert_eq!(out.primitives.len(), 1);
        assert_eq!(out.payloads.len(), 1);
        assert_eq!(out.clips.len(), 1);
        assert!(tf.is_some());
        let pl = out.payloads[0];
        assert_eq!(pl.p0, [0.0, 0.0]);
        assert_eq!(pl.p1, [1.0, 1.0]);
        assert_eq!(pl.image_address_mode(), TextureAddressMode::Repeat);
        let (t0, t1) = pl
            .image_subrect_tiling()
            .expect("full-image single-quad repeat must encode shader subrect tiling span");
        assert!(t1[0] - t0[0] >= 5.0);
        assert!(t1[1] - t0[1] >= 4.0);
        assert_eq!(out.primitives[0].border_token_or_tex, 52);
        assert_eq!(out.primitives[0].clip_idx, 0);
    }

    #[test]
    fn clamp_mode_emits_instanced_tiles_covering_viewport() {
        let desc = TiledImageDesc {
            tile_rect: Rect::new(100.0, 100.0, 100.0, 100.0),
            viewport: Rect::new(0.0, 0.0, 300.0, 200.0),
            texture_layer: 60,
            tiling_mode: TilingMode::HorizontalTwoWay,
            address_mode: TextureAddressMode::ClampToEdge,
            rotation: 0.0,
            flip_x: true,
            flip_y: false,
            sample_uv: None,
            tint: Token::NONE,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            pre_rotated_cw90: false,
            opacity: 0.75,
            z: 500,
            hdr_inspector: None,
        };
        let (out, tf) = emit_tiled_image(&desc);
        assert!(tf.is_none());
        assert!(out.primitives.len() >= 3);
        assert_eq!(out.payloads.len(), 1);
        assert_eq!(out.payloads[0].p0[0], 1.0);
        assert_eq!(out.payloads[0].p1[0], 0.0);
    }

    #[test]
    fn vertical_two_way_emits_column_only_tiles_along_y() {
        let desc = TiledImageDesc {
            tile_rect: Rect::new(80.0, 100.0, 50.0, 50.0),
            viewport: Rect::new(0.0, 0.0, 300.0, 250.0),
            texture_layer: 61,
            tiling_mode: TilingMode::VerticalTwoWay,
            address_mode: TextureAddressMode::ClampToEdge,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            sample_uv: None,
            tint: Token::NONE,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            pre_rotated_cw90: false,
            opacity: 1.0,
            z: 500,
            hdr_inspector: None,
        };
        let (out, tf) = emit_tiled_image(&desc);
        assert!(tf.is_none());
        assert!(out.primitives.len() >= 5);
        for prim in &out.primitives {
            assert!((prim.local_pos[0] - 80.0).abs() < 1e-4);
            assert!((prim.size[0] - 50.0).abs() < 1e-4);
        }
    }

    #[test]
    fn mirror_mode_uses_instanced_tiles_with_alternating_flipped_uvs() {
        let desc = TiledImageDesc {
            tile_rect: Rect::new(100.0, 100.0, 50.0, 50.0),
            viewport: Rect::new(0.0, 0.0, 200.0, 200.0),
            texture_layer: 62,
            tiling_mode: TilingMode::Mirror,
            address_mode: TextureAddressMode::Repeat,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            sample_uv: None,
            tint: Token::NONE,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            pre_rotated_cw90: false,
            opacity: 1.0,
            z: 500,
            hdr_inspector: None,
        };
        let (out, tf) = emit_tiled_image(&desc);
        assert!(tf.is_none());
        assert!(out.primitives.len() > 1);
        assert_eq!(out.payloads.len(), 4);

        let find_uv = |x: f32, y: f32| -> ([f32; 2], [f32; 2]) {
            let prim = out
                .primitives
                .iter()
                .find(|p| (p.local_pos[0] - x).abs() < 1e-3 && (p.local_pos[1] - y).abs() < 1e-3)
                .unwrap_or_else(|| panic!("expected tile at ({x}, {y})"));
            let pl = out.payloads[prim.extra_payload_idx as usize];
            (pl.p0, pl.p1)
        };

        assert_eq!(find_uv(100.0, 100.0), ([0.0, 0.0], [1.0, 1.0]));
        assert_eq!(find_uv(150.0, 100.0), ([1.0, 0.0], [0.0, 1.0]));
        assert_eq!(find_uv(50.0, 100.0), ([1.0, 0.0], [0.0, 1.0]));
        assert_eq!(find_uv(100.0, 150.0), ([0.0, 1.0], [1.0, 0.0]));
        assert_eq!(find_uv(100.0, 50.0), ([0.0, 1.0], [1.0, 0.0]));
        assert_eq!(find_uv(150.0, 150.0), ([1.0, 1.0], [0.0, 0.0]));
    }

    #[test]
    fn single_axis_two_way_mirror_modes_only_tile_and_flip_one_axis() {
        let h_desc = TiledImageDesc {
            tile_rect: Rect::new(100.0, 100.0, 50.0, 50.0),
            viewport: Rect::new(0.0, 0.0, 200.0, 200.0),
            texture_layer: 64,
            tiling_mode: TilingMode::HorizontalTwoWayMirror,
            address_mode: TextureAddressMode::Repeat,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            sample_uv: None,
            tint: Token::NONE,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            pre_rotated_cw90: false,
            opacity: 1.0,
            z: 500,
            hdr_inspector: None,
        };
        let (h_out, h_tf) = emit_tiled_image(&h_desc);
        assert!(h_tf.is_none());
        assert!(h_out.primitives.len() > 1);
        for p in &h_out.primitives {
            assert!((p.local_pos[1] - 100.0).abs() < 1e-3);
            let pl = h_out.payloads[p.extra_payload_idx as usize];
            assert!((pl.p0[1] - 0.0).abs() < 1e-5 && (pl.p1[1] - 1.0).abs() < 1e-5);
        }
        let h_even = h_out
            .primitives
            .iter()
            .find(|p| (p.local_pos[0] - 100.0).abs() < 1e-3)
            .unwrap();
        let h_odd = h_out
            .primitives
            .iter()
            .find(|p| (p.local_pos[0] - 150.0).abs() < 1e-3)
            .unwrap();
        assert_eq!(
            h_out.payloads[h_even.extra_payload_idx as usize].p0,
            [0.0, 0.0]
        );
        assert_eq!(
            h_out.payloads[h_odd.extra_payload_idx as usize].p0,
            [1.0, 0.0]
        );

        let v_desc = TiledImageDesc {
            tiling_mode: TilingMode::VerticalTwoWayMirror,
            ..h_desc
        };
        let (v_out, v_tf) = emit_tiled_image(&v_desc);
        assert!(v_tf.is_none());
        assert!(v_out.primitives.len() > 1);
        for p in &v_out.primitives {
            assert!((p.local_pos[0] - 100.0).abs() < 1e-3);
            let pl = v_out.payloads[p.extra_payload_idx as usize];
            assert!((pl.p0[0] - 0.0).abs() < 1e-5 && (pl.p1[0] - 1.0).abs() < 1e-5);
        }
        let v_even = v_out
            .primitives
            .iter()
            .find(|p| (p.local_pos[1] - 100.0).abs() < 1e-3)
            .unwrap();
        let v_odd = v_out
            .primitives
            .iter()
            .find(|p| (p.local_pos[1] - 150.0).abs() < 1e-3)
            .unwrap();
        assert_eq!(
            v_out.payloads[v_even.extra_payload_idx as usize].p0,
            [0.0, 0.0]
        );
        assert_eq!(
            v_out.payloads[v_odd.extra_payload_idx as usize].p0,
            [0.0, 1.0]
        );
    }

    #[test]
    fn half_brick_mode_offsets_odd_rows_by_half_tile_width() {
        let desc = TiledImageDesc {
            tile_rect: Rect::new(0.0, 0.0, 60.0, 40.0),
            viewport: Rect::new(0.0, 0.0, 180.0, 120.0),
            texture_layer: 63,
            tiling_mode: TilingMode::HalfBrick,
            address_mode: TextureAddressMode::Repeat,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            sample_uv: None,
            tint: Token::NONE,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            pre_rotated_cw90: false,
            opacity: 1.0,
            z: 500,
            hdr_inspector: None,
        };
        let (out, tf) = emit_tiled_image(&desc);
        assert!(tf.is_none());
        assert!(out.primitives.len() > 1);
        assert_eq!(out.payloads.len(), 1);

        let even_row_xs: Vec<f32> = out
            .primitives
            .iter()
            .filter(|p| (p.local_pos[1] - 0.0).abs() < 1e-3)
            .map(|p| p.local_pos[0])
            .collect();
        let odd_row_xs: Vec<f32> = out
            .primitives
            .iter()
            .filter(|p| (p.local_pos[1] - 40.0).abs() < 1e-3)
            .map(|p| p.local_pos[0])
            .collect();

        assert!(even_row_xs.contains(&0.0));
        assert!(even_row_xs.contains(&60.0));
        assert!(even_row_xs.contains(&120.0));
        assert!(odd_row_xs.contains(&-30.0));
        assert!(odd_row_xs.contains(&30.0));
        assert!(odd_row_xs.contains(&90.0));
        assert!(odd_row_xs.contains(&150.0));
    }

    #[test]
    fn push_tiled_image_preserves_viewport_clip_at_45_deg_and_eccentric_offset() {
        let viewport = Rect::new(40.0, 20.0, 480.0, 320.0);
        let tile_rect = Rect::new(340.0, 220.0, 80.0, 60.0);
        for (address_mode, tiling_mode) in [
            (TextureAddressMode::Repeat, TilingMode::FourWay),
            (TextureAddressMode::ClampToEdge, TilingMode::FourWay),
            (TextureAddressMode::Repeat, TilingMode::Mirror),
            (TextureAddressMode::Repeat, TilingMode::HalfBrick),
        ] {
            let desc = TiledImageDesc {
                tile_rect,
                viewport,
                texture_layer: 70,
                tiling_mode,
                address_mode,
                rotation: FRAC_PI_4,
                flip_x: false,
                flip_y: false,
                sample_uv: None,
                tint: Token::NONE,
                channel_mask: ImageChannelMask::Rgba,
                enable_alpha: true,
                filter: ExternalTextureFilter::Bilinear,
                pre_rotated_cw90: false,
                opacity: 1.0,
                z: 690,
                hdr_inspector: None,
            };
            let mut collector = crate::SceneCollector::new(1);
            collector.push_tiled_image(0x7100, &desc);
            assert!(!collector.primitives.is_empty());
            let expected_clip = [40.0, 20.0, 520.0, 340.0];
            for prim in &collector.primitives {
                assert_ne!(prim.clip_idx, unbound_gpu::CLIP_NONE);
                let clip = collector.clips[prim.clip_idx as usize];
                for (i, (&actual, &exp)) in
                    clip.aabb_clip.iter().zip(expected_clip.iter()).enumerate()
                {
                    assert!(
                        (actual - exp).abs() < 1e-3,
                        "mode={tiling_mode:?} addr={address_mode:?}: clip[{i}]={actual} expected={exp}",
                    );
                }
                assert_ne!(prim.transform_idx, 0, "rotated tiling must keep local_tf");
            }
        }
    }

    #[test]
    fn push_tiled_image_preserves_viewport_clip_at_90_deg_and_free_angle() {
        use core::f32::consts::FRAC_PI_2;
        let viewport = Rect::new(0.0, 0.0, 640.0, 360.0);
        let tile_rect = Rect::new(460.0, 240.0, 100.0, 64.0);
        for rotation in [FRAC_PI_2, -FRAC_PI_2, 1.13_f32] {
            let desc = TiledImageDesc {
                tile_rect,
                viewport,
                texture_layer: 71,
                tiling_mode: TilingMode::FourWay,
                address_mode: TextureAddressMode::Repeat,
                rotation,
                flip_x: false,
                flip_y: false,
                sample_uv: None,
                tint: Token::NONE,
                channel_mask: ImageChannelMask::Rgba,
                enable_alpha: true,
                filter: ExternalTextureFilter::Bilinear,
                pre_rotated_cw90: false,
                opacity: 1.0,
                z: 690,
                hdr_inspector: None,
            };
            let mut collector = crate::SceneCollector::new(1);
            collector.push_tiled_image(0x7101, &desc);
            assert_eq!(collector.primitives.len(), 1);
            let prim = collector.primitives[0];
            let clip = collector.clips[prim.clip_idx as usize];
            assert!((clip.aabb_clip[0] - 0.0).abs() < 1e-3);
            assert!((clip.aabb_clip[1] - 0.0).abs() < 1e-3);
            assert!((clip.aabb_clip[2] - 640.0).abs() < 1e-3);
            assert!((clip.aabb_clip[3] - 360.0).abs() < 1e-3);
        }
    }

    #[test]
    fn push_tiled_image_applies_outer_parent_transform_without_rotating_viewport_clip() {
        let mut collector = crate::SceneCollector::new(1);
        let parent_offset = Vec2::new(100.0, 50.0);
        collector.push_transform(unbound_gpu::GpuTransform::from_affine(
            Affine2::translation(parent_offset),
        ));
        let outer_rect = Rect::new(0.0, 0.0, 500.0, 300.0);
        collector.push_clip(GpuClipNode::from_aabb([0.0, 0.0, 500.0, 300.0]), outer_rect);

        let desc = TiledImageDesc {
            tile_rect: Rect::new(320.0, 180.0, 64.0, 64.0),
            viewport: Rect::new(20.0, 10.0, 400.0, 250.0),
            texture_layer: 72,
            tiling_mode: TilingMode::FourWay,
            address_mode: TextureAddressMode::Repeat,
            rotation: FRAC_PI_4,
            flip_x: false,
            flip_y: false,
            sample_uv: None,
            tint: Token::NONE,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            pre_rotated_cw90: false,
            opacity: 1.0,
            z: 690,
            hdr_inspector: None,
        };
        collector.push_tiled_image(0x7102, &desc);
        collector.pop_clip();
        collector.pop_transform();

        assert_eq!(collector.primitives.len(), 1);
        let prim = collector.primitives[0];
        let clip = collector.clips[prim.clip_idx as usize];
        let expected = [120.0, 60.0, 520.0, 310.0];
        for (i, (&actual, &exp)) in clip.aabb_clip.iter().zip(expected.iter()).enumerate() {
            assert!(
                (actual - exp).abs() < 1e-3,
                "clip[{i}]={actual} expected={exp}",
            );
        }
    }

    #[test]
    fn mirrored_repeat_uses_single_quad_hardware_path_for_all_mirror_modes() {
        assert!(TilingMode::Mirror.supports_hardware_mirror_repeat());
        assert!(TilingMode::HorizontalTwoWayMirror.supports_hardware_mirror_repeat());
        assert!(TilingMode::VerticalTwoWayMirror.supports_hardware_mirror_repeat());
        assert!(!TilingMode::FourWay.supports_hardware_mirror_repeat());
        assert!(!TilingMode::HalfBrick.supports_hardware_mirror_repeat());

        for mode in [
            TilingMode::Mirror,
            TilingMode::HorizontalTwoWayMirror,
            TilingMode::VerticalTwoWayMirror,
        ] {
            let desc = TiledImageDesc {
                tile_rect: Rect::new(100.0, 100.0, 50.0, 50.0),
                viewport: Rect::new(0.0, 0.0, 260.0, 220.0),
                texture_layer: 75,
                tiling_mode: mode,
                address_mode: TextureAddressMode::MirroredRepeat,
                filter: ExternalTextureFilter::Lanczos2,
                ..TiledImageDesc::default()
            };
            let (out, tf) = emit_tiled_image(&desc);
            assert!(tf.is_none());
            assert_eq!(
                out.primitives.len(),
                1,
                "mode={mode:?} should emit a single hardware-mirrored quad"
            );
            assert_eq!(out.payloads.len(), 1);
            let pl = out.payloads[0];
            assert_eq!(pl.p0, [0.0, 0.0]);
            assert_eq!(pl.p1, [1.0, 1.0]);
            assert_eq!(pl.image_filter(), ExternalTextureFilter::Lanczos2);
            assert_eq!(pl.image_address_mode(), TextureAddressMode::MirroredRepeat);
            assert!(pl.image_subrect_tiling().is_some());
        }
    }

    #[test]
    fn single_quad_flip_uv_anchors_origin_tile_across_even_and_odd_spans() {
        let cases = [
            (
                Rect::new(100.0, 100.0, 50.0, 50.0),
                Rect::new(0.0, 0.0, 250.0, 200.0),
            ),
            (
                Rect::new(150.0, 50.0, 50.0, 50.0),
                Rect::new(0.0, 0.0, 300.0, 250.0),
            ),
        ];
        for (tile_rect, viewport) in cases {
            for (flip_x, flip_y) in [(false, false), (true, false), (false, true), (true, true)] {
                let desc = TiledImageDesc {
                    tile_rect,
                    viewport,
                    texture_layer: 76,
                    tiling_mode: TilingMode::Mirror,
                    address_mode: TextureAddressMode::MirroredRepeat,
                    flip_x,
                    flip_y,
                    ..TiledImageDesc::default()
                };
                let (out, _) = emit_tiled_image(&desc);
                assert_eq!(out.primitives.len(), 1);
                let prim = out.primitives[0];
                let pl = out.payloads[0];
                assert_eq!(pl.p0, [0.0, 0.0]);
                assert_eq!(pl.p1, [1.0, 1.0]);
                let (t0, t1) = pl
                    .image_subrect_tiling()
                    .expect("single-quad mirror tiling must encode shader tile grid span");

                let tx0 = (tile_rect.origin.x - prim.local_pos[0]) / prim.size[0];
                let tx1 = (tile_rect.max().x - prim.local_pos[0]) / prim.size[0];
                let u_left = t0[0] + (t1[0] - t0[0]) * tx0;
                let u_right = t0[0] + (t1[0] - t0[0]) * tx1;

                let ty0 = (tile_rect.origin.y - prim.local_pos[1]) / prim.size[1];
                let ty1 = (tile_rect.max().y - prim.local_pos[1]) / prim.size[1];
                let v_top = t0[1] + (t1[1] - t0[1]) * ty0;
                let v_bottom = t0[1] + (t1[1] - t0[1]) * ty1;

                let (exp_u0, exp_u1) = if flip_x { (1.0, 0.0) } else { (0.0, 1.0) };
                let (exp_v0, exp_v1) = if flip_y { (1.0, 0.0) } else { (0.0, 1.0) };
                assert!((u_left - exp_u0).abs() < 1e-4 && (u_right - exp_u1).abs() < 1e-4);
                assert!((v_top - exp_v0).abs() < 1e-4 && (v_bottom - exp_v1).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn subrect_and_prerotated_tiling_unify_onto_single_quad_pipeline() {
        for (mode, addr) in [
            (TilingMode::FourWay, TextureAddressMode::Repeat),
            (TilingMode::Mirror, TextureAddressMode::MirroredRepeat),
        ] {
            let desc = TiledImageDesc {
                tile_rect: Rect::new(100.0, 100.0, 50.0, 50.0),
                viewport: Rect::new(0.0, 0.0, 200.0, 200.0),
                texture_layer: 77,
                tiling_mode: mode,
                address_mode: addr,
                sample_uv: Some(Rect::new(0.2, 0.1, 0.4, 0.3)),
                filter: ExternalTextureFilter::Mitchell,
                pre_rotated_cw90: true,
                flip_x: true,
                flip_y: false,
                ..TiledImageDesc::default()
            };
            let (out, tf) = emit_tiled_image(&desc);
            assert!(tf.is_none());
            assert_eq!(
                out.primitives.len(),
                1,
                "mode={mode:?} should reuse single-quad tiling pipeline"
            );
            assert_eq!(out.payloads.len(), 1);
            let pl = out.payloads[0];
            assert_eq!(pl.image_address_mode(), addr);
            assert_eq!(pl.image_filter(), ExternalTextureFilter::Mitchell);
            assert!(pl.image_rotate_ccw90());
            assert!((pl.p0[0] - 0.2).abs() < 1e-5 && (pl.p0[1] - 0.1).abs() < 1e-5);
            assert!((pl.p1[0] - 0.6).abs() < 1e-5 && (pl.p1[1] - 0.4).abs() < 1e-5);
            let (t0, t1) = pl
                .image_subrect_tiling()
                .expect("single-quad subrect tiling must record tile grid UV span");
            assert!(t0[0] > t1[0], "flip_x should invert logical tile U span");
            assert!(
                t0[1] < t1[1],
                "unflipped flip_y should keep logical tile V span ascending"
            );
        }
    }

    #[test]
    fn multi_quad_fallback_sets_no_aa_and_maps_prerotated_cw90_flip_axes() {
        let desc = TiledImageDesc {
            tile_rect: Rect::new(100.0, 100.0, 50.0, 50.0),
            viewport: Rect::new(0.0, 0.0, 200.0, 200.0),
            texture_layer: 77,
            tiling_mode: TilingMode::Mirror,
            address_mode: TextureAddressMode::ClampToEdge,
            sample_uv: Some(Rect::new(0.2, 0.1, 0.4, 0.3)),
            filter: ExternalTextureFilter::Mitchell,
            pre_rotated_cw90: true,
            ..TiledImageDesc::default()
        };
        let (out, _) = emit_tiled_image(&desc);
        assert!(out.primitives.len() > 1);
        assert_eq!(out.payloads.len(), 4);

        for prim in &out.primitives {
            let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            assert_eq!(ty, PrimType::Image);
            assert_ne!(
                flags & PrimFlags::NO_AA.bits(),
                0,
                "instanced tile primitives must set FLAG_NO_AA to prevent seam bleed"
            );
        }

        let (u_min, u_max) = (0.2_f32, 0.6_f32);
        let (v_min, v_max) = (0.1_f32, 0.4_f32);
        let approx =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5;

        for pl in &out.payloads {
            assert_eq!(pl.image_filter(), ExternalTextureFilter::Mitchell);
            assert!(pl.image_rotate_ccw90());
        }
        assert!(
            approx(out.payloads[0].p0, [u_min, v_min])
                && approx(out.payloads[0].p1, [u_max, v_max])
        );
        assert!(
            approx(out.payloads[1].p0, [u_min, v_max])
                && approx(out.payloads[1].p1, [u_max, v_min])
        );
        assert!(
            approx(out.payloads[2].p0, [u_max, v_min])
                && approx(out.payloads[2].p1, [u_min, v_max])
        );
        assert!(
            approx(out.payloads[3].p0, [u_max, v_max])
                && approx(out.payloads[3].p1, [u_min, v_min])
        );
    }

    #[test]
    fn tiled_image_preserves_subrect_tile_and_extended_inspector_orthogonally() {
        let hdr = unbound_gpu::HdrInspectorParams {
            exposure_ev: -2.0,
            source_srgb: false,
            ..unbound_gpu::HdrInspectorParams::default()
        };
        let single_quad = TiledImageDesc {
            tile_rect: Rect::new(20.0, 20.0, 64.0, 64.0),
            viewport: Rect::new(0.0, 0.0, 256.0, 256.0),
            texture_layer: 12,
            tiling_mode: TilingMode::FourWay,
            address_mode: TextureAddressMode::Repeat,
            sample_uv: Some(Rect::new(0.1, 0.2, 0.5, 0.4)),
            ..TiledImageDesc::default()
        }
        .with_hdr_inspector(hdr);
        let (out_single, _) = emit_tiled_image(&single_quad);
        assert_eq!(out_single.primitives.len(), 1);
        assert_eq!(out_single.inspector_params.len(), 1);
        assert_eq!(out_single.inspector_params[0], hdr.to_gpu_params());
        let pl = out_single.payloads[0];
        assert!(pl.image_subrect_tiling().is_some());
        assert_eq!(pl.image_extended_inspector_idx(), Some(0));
        assert!(pl.image_linear_input());

        let instanced = single_quad.hdr_inspector(Some(hdr));
        let instanced = TiledImageDesc {
            tiling_mode: TilingMode::Mirror,
            address_mode: TextureAddressMode::ClampToEdge,
            ..instanced
        };
        let (out_inst, _) = emit_tiled_image(&instanced);
        assert!(out_inst.primitives.len() > 1);
        assert_eq!(out_inst.inspector_params.len(), 1);
        for payload in &out_inst.payloads {
            assert_eq!(payload.image_extended_inspector_idx(), Some(0));
            assert!(payload.image_linear_input());
        }
    }
}
