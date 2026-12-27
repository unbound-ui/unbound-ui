use bytemuck::{Pod, Zeroable};

use unbound_math::corner::{
    CORNER_N_ROUND, canonicalize_corner_n, decode_corner_n_u6, encode_corner_n_u6,
};
use unbound_math::{f16_to_f32, f32_to_f16};

pub const PRIMITIVE_STRIDE: usize = 64;

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PrimType {
    #[default]
    RoundedRect = 0,
    Image = 1,
    Glyph = 2,
    GlyphColor = 3,
    Curve = 4,
    Stroke = 5,
    Shadow = 6,
    Line = 7,
    ProceduralGrid = 8,
    Triangle = 9,
    Arc = 10,
    ConcaveCorner = 11,
}

impl PrimType {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Image,
            2 => Self::Glyph,
            3 => Self::GlyphColor,
            4 => Self::Curve,
            5 => Self::Stroke,
            6 => Self::Shadow,
            7 => Self::Line,
            8 => Self::ProceduralGrid,
            9 => Self::Triangle,
            10 => Self::Arc,
            11 => Self::ConcaveCorner,
            _ => Self::RoundedRect,
        }
    }

    #[must_use]
    pub const fn is_text(self) -> bool {
        matches!(self, Self::Glyph | Self::GlyphColor)
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    #[default]
    Normal = 0,
    Additive = 1,
    Multiply = 2,
    Replace = 3,
}

impl BlendMode {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Additive,
            2 => Self::Multiply,
            3 => Self::Replace,
            _ => Self::Normal,
        }
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubElement {
    #[default]
    Shadow = 0,
    Background = 1,
    Content = 2,
    InnerShadow = 3,
    Border = 4,
    FocusRing = 5,
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PassLayer {
    #[default]
    Canvas = 0,
    Ui = 1,
    Overlay = 2,
    Modal = 3,
    Debug = 255,
}

impl PassLayer {
    #[must_use]
    pub const fn portal(depth: u8) -> Self {
        if depth > 254 {
            Self::Debug
        } else {
            Self::from_u8(2u8.saturating_add(depth))
        }
    }

    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Canvas,
            1 => Self::Ui,
            255 => Self::Debug,
            _ => Self::Overlay,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct FramePushConstants {
    pub primitives_bda: u64,
    pub transforms_bda: u64,
    pub clips_bda: u64,
    pub theme_lut_bda: u64,
    pub payloads_bda: u64,
    pub camera_chunk: [i32; 2],
    pub camera_local: [f32; 2],
    pub viewport_size: [f32; 2],
    pub camera_zoom: f32,
    pub dpi_scale: f32,
}

impl FramePushConstants {
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;
}

#[repr(C, align(64))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuPrimitiveInstance {
    pub chunk_id: [i32; 2],
    pub local_pos: [f32; 2],
    pub size: [f32; 2],
    pub corner_radii: [u16; 4],
    pub border_width: u16,
    pub shadow_blur: u16,
    pub transform_idx: u32,
    pub clip_idx: u32,
    pub fill_token_or_uv: u32,
    pub border_token_or_tex: u32,
    pub prim_type_and_flags: u32,
    pub z_and_opacity: u32,
    pub extra_payload_idx: u32,
}

pub const TRANSFORM_ANIMATED_BIT: u32 = 1 << 31;
pub const TRANSFORM_INDEX_MASK: u32 = !TRANSFORM_ANIMATED_BIT;

const CORNER_CURVE_SHIFT: u32 = 10;
const CORNER_CURVE_MASK: u32 = 0x3F;

impl GpuPrimitiveInstance {
    #[must_use]
    pub const fn pack_type(prim: PrimType, blend: BlendMode, flags: u16) -> u32 {
        (prim as u32) | (((blend as u32) & 0x03) << 8) | ((flags as u32) << 16)
    }

    #[must_use]
    pub const fn unpack_type(word: u32) -> (PrimType, BlendMode, u16) {
        (
            PrimType::from_u8((word & 0xff) as u8),
            BlendMode::from_u8(((word >> 8) & 0x03) as u8),
            (word >> 16) as u16,
        )
    }

    #[inline]
    #[must_use]
    pub const fn prim_type(&self) -> PrimType {
        PrimType::from_u8((self.prim_type_and_flags & 0xff) as u8)
    }

    #[inline]
    #[must_use]
    pub const fn blend_mode(&self) -> BlendMode {
        BlendMode::from_u8(((self.prim_type_and_flags >> 8) & 0x03) as u8)
    }

    #[inline]
    #[must_use]
    pub const fn corner_curve_code(&self) -> u8 {
        ((self.prim_type_and_flags >> CORNER_CURVE_SHIFT) & CORNER_CURVE_MASK) as u8
    }

    #[inline]
    #[must_use]
    pub fn corner_n(&self) -> f32 {
        decode_corner_n_u6(self.corner_curve_code())
    }

    #[inline]
    pub fn set_corner_n(&mut self, n: f32) {
        let code = u32::from(encode_corner_n_u6(n)) & CORNER_CURVE_MASK;
        self.prim_type_and_flags = (self.prim_type_and_flags
            & !(CORNER_CURVE_MASK << CORNER_CURVE_SHIFT))
            | (code << CORNER_CURVE_SHIFT);
    }

    #[inline]
    #[must_use]
    pub fn with_corner_n(mut self, n: f32) -> Self {
        self.set_corner_n(n);
        self
    }

    #[inline]
    #[must_use]
    pub const fn is_corner_exempt(&self) -> bool {
        (((self.prim_type_and_flags >> 16) as u16) & PrimFlags::CORNER_EXEMPT.bits()) != 0
    }

    #[inline]
    #[must_use]
    pub const fn with_corner_exempt(mut self) -> Self {
        self.prim_type_and_flags |= (PrimFlags::CORNER_EXEMPT.bits() as u32) << 16;
        self
    }

    #[inline]
    #[must_use]
    pub const fn is_filled_with(&self, token: unbound_theme::Token) -> bool {
        if token.raw() == unbound_theme::Token::NONE.raw() {
            return false;
        }
        if (self.z_and_opacity & 0xffff) == 0 {
            return false;
        }
        let flags = (self.prim_type_and_flags >> 16) as u16;
        let non_token_fill_mask = PrimFlags::DIRECT_RGBA_FILL.bits()
            | PrimFlags::GRADIENT_LINEAR.bits()
            | PrimFlags::GRADIENT_RADIAL.bits()
            | PrimFlags::CHECKERBOARD.bits();
        if (flags & non_token_fill_mask) != 0 {
            return false;
        }
        let is_solid_prim = matches!(
            self.prim_type(),
            PrimType::RoundedRect
                | PrimType::Curve
                | PrimType::Line
                | PrimType::Triangle
                | PrimType::Arc
                | PrimType::ConcaveCorner
        );
        is_solid_prim && self.fill_token_or_uv == token.raw() as u32
    }

    #[must_use]
    pub const fn pack_z_opacity(depth: u16, opacity: f32) -> u32 {
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let o = (clamped * 65535.0 + 0.5) as u32;
        ((depth as u32) << 16) | (o & 0xffff)
    }

    #[inline]
    #[must_use]
    pub const fn depth_u16(&self) -> u16 {
        (self.z_and_opacity >> 16) as u16
    }

    #[inline]
    #[must_use]
    pub fn opacity(&self) -> f32 {
        (self.z_and_opacity & 0xffff) as f32 / 65535.0
    }

    #[inline]
    #[must_use]
    pub fn depth(&self) -> f32 {
        self.depth_u16() as f32 / 65535.0
    }

    #[inline]
    #[must_use]
    pub const fn is_animated(&self) -> bool {
        self.transform_idx & TRANSFORM_ANIMATED_BIT != 0
    }

    #[inline]
    #[must_use]
    pub const fn transform_index(&self) -> u32 {
        self.transform_idx & TRANSFORM_INDEX_MASK
    }

    #[inline]
    #[must_use]
    pub fn radii(&self) -> [f32; 4] {
        [
            f16_to_f32(self.corner_radii[0]),
            f16_to_f32(self.corner_radii[1]),
            f16_to_f32(self.corner_radii[2]),
            f16_to_f32(self.corner_radii[3]),
        ]
    }

    #[inline]
    pub fn set_radii(&mut self, radii: [f32; 4]) {
        self.corner_radii = [
            f32_to_f16(radii[0]),
            f32_to_f16(radii[1]),
            f32_to_f16(radii[2]),
            f32_to_f16(radii[3]),
        ];
    }

    #[inline]
    #[must_use]
    pub fn border_width(&self) -> f32 {
        f16_to_f32(self.border_width)
    }

    #[inline]
    pub fn set_border_width(&mut self, w: f32) {
        self.border_width = f32_to_f16(w);
    }

    #[inline]
    #[must_use]
    pub fn shadow_blur(&self) -> f32 {
        f16_to_f32(self.shadow_blur)
    }

    #[inline]
    pub fn set_shadow_blur(&mut self, b: f32) {
        self.shadow_blur = f32_to_f16(b);
    }

    #[inline]
    #[must_use]
    pub fn bounds_with_shadow(&self) -> ([f32; 2], [f32; 2]) {
        let pad = self.shadow_blur() * 3.0;
        (
            [self.local_pos[0] - pad, self.local_pos[1] - pad],
            [
                self.local_pos[0] + self.size[0] + pad,
                self.local_pos[1] + self.size[1] + pad,
            ],
        )
    }
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuClipNode {
    pub aabb_clip: [f32; 4],
    pub rounded_clip_0: [f32; 4],
    pub rounded_clip_1: [f32; 4],
    pub radii_0: [u16; 4],
    pub radii_1: [u16; 4],
    pub corner_n: [f32; 2],
    pub _pad: [u32; 2],
}

pub const NOOP_ROUNDED_CLIP: [f32; 4] = [0.0, 0.0, 1.0e9, 1.0e9];

#[inline]
#[must_use]
pub const fn is_finite_rounded_clip(rect: [f32; 4]) -> bool {
    rect[2] < 1.0e8 && rect[3] < 1.0e8
}

impl Default for GpuClipNode {
    fn default() -> Self {
        Self {
            aabb_clip: [0.0; 4],
            rounded_clip_0: NOOP_ROUNDED_CLIP,
            rounded_clip_1: NOOP_ROUNDED_CLIP,
            radii_0: [0; 4],
            radii_1: [0; 4],
            corner_n: [CORNER_N_ROUND, CORNER_N_ROUND],
            _pad: [0, 0],
        }
    }
}

pub const CLIP_NONE: u32 = u32::MAX;

pub const CLIP_FLAG_CORNER_EXEMPT: u32 = 1 << 0;
pub const CLIP_FLAG_SPATIAL_CLIP: u32 = 1 << 1;

impl GpuClipNode {
    #[must_use]
    pub fn from_aabb(aabb: [f32; 4]) -> Self {
        Self {
            aabb_clip: aabb,
            rounded_clip_0: NOOP_ROUNDED_CLIP,
            radii_0: [0; 4],
            rounded_clip_1: NOOP_ROUNDED_CLIP,
            radii_1: [0; 4],
            corner_n: [CORNER_N_ROUND, CORNER_N_ROUND],
            _pad: [0, 0],
        }
    }

    #[inline]
    pub fn set_corner_n(&mut self, slot: usize, n: f32) {
        if let Some(target) = self.corner_n.get_mut(slot) {
            *target = canonicalize_corner_n(n);
        }
    }

    #[inline]
    #[must_use]
    pub fn with_corner_n(mut self, slot: usize, n: f32) -> Self {
        self.set_corner_n(slot, n);
        self
    }

    #[inline]
    pub fn set_corner_n_pair(&mut self, n0: f32, n1: f32) {
        self.corner_n = [canonicalize_corner_n(n0), canonicalize_corner_n(n1)];
    }

    #[inline]
    #[must_use]
    pub fn with_corner_n_pair(mut self, n0: f32, n1: f32) -> Self {
        self.set_corner_n_pair(n0, n1);
        self
    }

    #[inline]
    #[must_use]
    pub const fn is_corner_exempt(&self) -> bool {
        (self._pad[0] & CLIP_FLAG_CORNER_EXEMPT) != 0
    }

    #[inline]
    pub fn set_corner_exempt(&mut self, exempt: bool) {
        if exempt {
            self._pad[0] |= CLIP_FLAG_CORNER_EXEMPT;
        } else {
            self._pad[0] &= !CLIP_FLAG_CORNER_EXEMPT;
        }
    }

    #[inline]
    #[must_use]
    pub fn with_corner_exempt(mut self) -> Self {
        self.set_corner_exempt(true);
        self
    }

    #[inline]
    #[must_use]
    pub const fn has_spatial_clip(&self) -> bool {
        (self._pad[0] & CLIP_FLAG_SPATIAL_CLIP) != 0
    }

    #[inline]
    #[must_use]
    pub const fn spatial_clip_idx(&self) -> Option<u32> {
        if self.has_spatial_clip() {
            Some(self._pad[1])
        } else {
            None
        }
    }

    #[inline]
    pub fn set_spatial_clip_idx(&mut self, idx: Option<u32>) {
        match idx {
            Some(i) => {
                self._pad[0] |= CLIP_FLAG_SPATIAL_CLIP;
                self._pad[1] = i;
            }
            None => {
                self._pad[0] &= !CLIP_FLAG_SPATIAL_CLIP;
                self._pad[1] = 0;
            }
        }
    }

    #[inline]
    #[must_use]
    pub fn with_spatial_clip_idx(mut self, idx: u32) -> Self {
        self.set_spatial_clip_idx(Some(idx));
        self
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.aabb_clip[0] >= self.aabb_clip[2] || self.aabb_clip[1] >= self.aabb_clip[3]
    }
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuTransform {
    pub linear: [f32; 4],
    pub translation: [f32; 2],
    pub scale_hint: f32,
    pub flags: u32,
}

impl Default for GpuTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl GpuTransform {
    pub const IDENTITY: Self = Self {
        linear: [1.0, 0.0, 0.0, 1.0],
        translation: [0.0, 0.0],
        scale_hint: 1.0,
        flags: 0,
    };

    #[must_use]
    pub fn from_affine(m: unbound_math::Affine2) -> Self {
        Self {
            linear: [m.m00, m.m10, m.m01, m.m11],
            translation: [m.tx, m.ty],
            scale_hint: m.max_scale(),
            flags: 0,
        }
    }

    #[must_use]
    pub fn to_affine(self) -> unbound_math::Affine2 {
        unbound_math::Affine2 {
            m00: self.linear[0],
            m10: self.linear[1],
            m01: self.linear[2],
            m11: self.linear[3],
            tx: self.translation[0],
            ty: self.translation[1],
        }
    }

    #[inline]
    #[must_use]
    pub const fn is_identity(&self) -> bool {
        self.linear[0] == 1.0
            && self.linear[1] == 0.0
            && self.linear[2] == 0.0
            && self.linear[3] == 1.0
            && self.translation[0] == 0.0
            && self.translation[1] == 0.0
    }
}

#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct TransformFlags(pub u32);

impl TransformFlags {
    pub const EMPTY: Self = Self(0);
    pub const ANIMATED: Self = Self(1 << 0);
    pub const UNIFORM_SCALE: Self = Self(1 << 1);
    pub const MIRROR_X: Self = Self(1 << 2);
    pub const SKIP: Self = Self(1 << 3);

    #[inline]
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[inline]
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl core::ops::BitOr for TransformFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageChannelMask {
    #[default]
    Rgba = 0,
    Red = 1,
    Green = 2,
    Blue = 3,
    Alpha = 4,
    Luma = 5,
}

pub const IMAGE_CHANNEL_MASK: u32 = 0x7;

pub const IMAGE_FLAG_DISABLE_ALPHA: u32 = 1 << 3;

pub const IMAGE_FILTER_SHIFT: u32 = 4;

pub const IMAGE_FILTER_MASK: u32 = 0x7 << IMAGE_FILTER_SHIFT;

pub const IMAGE_FLAG_HALO_UV: u32 = 1 << 7;

pub const IMAGE_FLAG_ROTATE_CCW90: u32 = 1 << 8;

pub const IMAGE_ADDRESS_MODE_SHIFT: u32 = 9;

pub const IMAGE_ADDRESS_MODE_MASK: u32 = 0x3 << IMAGE_ADDRESS_MODE_SHIFT;

pub const IMAGE_FLAG_LINEAR_INPUT: u32 = 1 << 11;

pub const IMAGE_FLAG_INSPECTOR_PARAMS: u32 = 1 << 12;

pub const IMAGE_FLAG_LINEAR_SOURCE: u32 = 1 << 13;

pub const IMAGE_FLAG_SUBRECT_TILE: u32 = 1 << 14;

pub const IMAGE_FLAG_EXTENDED_INSPECTOR: u32 = 1 << 15;

pub const IMAGE_FLAG_COMPARE_DIFF: u32 = 1 << 16;
pub const IMAGE_FLAG_TRANSPARENT_BORDER: u32 = 1 << 17;

pub const INSPECTOR_TONEMAP_LINEAR: u32 = 0;
pub const INSPECTOR_TONEMAP_ACES_FILMIC: u32 = 1;
pub const INSPECTOR_TONEMAP_AGX: u32 = 2;
pub const INSPECTOR_TONEMAP_KHRONOS_PBR_NEUTRAL: u32 = 3;
pub const INSPECTOR_TONEMAP_REINHARD_EXTENDED: u32 = 4;

pub const INSPECTOR_CHANNEL_RGBA: u32 = 0;
pub const INSPECTOR_CHANNEL_RGB: u32 = 1;
pub const INSPECTOR_CHANNEL_RED: u32 = 2;
pub const INSPECTOR_CHANNEL_GREEN: u32 = 3;
pub const INSPECTOR_CHANNEL_BLUE: u32 = 4;
pub const INSPECTOR_CHANNEL_ALPHA: u32 = 5;
pub const INSPECTOR_CHANNEL_LUMA: u32 = 6;

pub const INSPECTOR_ALPHA_STRAIGHT: u32 = 0;
pub const INSPECTOR_ALPHA_PREMULTIPLIED: u32 = 1;
pub const INSPECTOR_ALPHA_OPAQUE: u32 = 2;

pub const INSPECTOR_NORMAL_NONE: u32 = 0;
pub const INSPECTOR_NORMAL_RG_RECONSTRUCT_Z: u32 = 1;
pub const INSPECTOR_NORMAL_DXT5NM: u32 = 2;

pub const INSPECTOR_FLAG_SRGB_OUTPUT: u32 = 1 << 0;
pub const INSPECTOR_FLAG_SOURCE_SRGB: u32 = 1 << 1;
pub const INSPECTOR_FLAG_RANGE_ENABLED: u32 = 1 << 2;
pub const INSPECTOR_FLAG_SNORM_REMAP: u32 = 1 << 3;
pub const INSPECTOR_FLAG_FLIP_NORMAL_GREEN: u32 = 1 << 4;
pub const INSPECTOR_FLAG_DIAG_ENABLED: u32 = 1 << 5;
pub const INSPECTOR_FLAG_DIAG_NAN: u32 = 1 << 6;
pub const INSPECTOR_FLAG_DIAG_INF: u32 = 1 << 7;
pub const INSPECTOR_FLAG_DIAG_NEGATIVE: u32 = 1 << 8;
pub const INSPECTOR_FLAG_DIAG_OVEREXPOSED: u32 = 1 << 9;

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuInspectorParams {
    pub tone_map_op: u32,
    pub channel_mode: u32,
    pub alpha_mode: u32,
    pub normal_mode: u32,
    pub exposure_ev: f32,
    pub gamma: f32,
    pub reinhard_white_point: f32,
    pub mip_level: f32,
    pub range_min: f32,
    pub range_max: f32,
    pub overexposure_threshold: f32,
    pub flags: u32,
    pub _reserved: [u32; 4],
}

impl GpuInspectorParams {
    pub const STRIDE: usize = core::mem::size_of::<Self>();
}

pub const COMPARE_MODE_WIPE: u32 = 0;
pub const COMPARE_MODE_BLEND: u32 = 1;
pub const COMPARE_MODE_BLINK: u32 = 2;
pub const COMPARE_MODE_CHECKERBOARD: u32 = 3;
pub const COMPARE_MODE_DIFF: u32 = 4;

pub const COMPARE_DIFF_OP_SIGNED: u32 = 0;
pub const COMPARE_DIFF_OP_ABS: u32 = 1;
pub const COMPARE_DIFF_OP_SQUARED: u32 = 2;
pub const COMPARE_DIFF_OP_REL_ABS: u32 = 3;
pub const COMPARE_DIFF_OP_TOLERANCE: u32 = 4;

pub const COMPARE_COLORMAP_GRAYSCALE: u32 = 0;
pub const COMPARE_COLORMAP_POS_NEG: u32 = 1;
pub const COMPARE_COLORMAP_TURBO: u32 = 2;
pub const COMPARE_COLORMAP_FALSE_COLOR_LOG: u32 = 3;

pub const COMPARE_FLAG_LINEAR_DIFF_SPACE: u32 = 1 << 0;
pub const COMPARE_FLAG_SWAP_DIRECTION: u32 = 1 << 1;
pub const COMPARE_FLAG_COLORBLIND_SAFE: u32 = 1 << 2;
pub const COMPARE_FLAG_ALPHA_CHECKERBOARD: u32 = 1 << 3;
pub const COMPARE_FLAG_VERTICAL_WIPE: u32 = 1 << 4;
pub const COMPARE_FLAG_SECOND_LINEAR_SOURCE: u32 = 1 << 5;
pub const COMPARE_FLAG_PRIMARY_LINEAR_SOURCE: u32 = 1 << 6;
pub const COMPARE_FLAG_SCREEN_SPACE_WIPE: u32 = 1 << 7;
pub const COMPARE_FLAG_WIPE_CLIP_RECT: u32 = 1 << 8;

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuCompareDiffParams {
    pub second_texture_slot: u32,
    pub mode: u32,
    pub diff_op: u32,
    pub color_map: u32,
    pub second_uv0: [f32; 2],
    pub second_uv1: [f32; 2],
    pub align_offset_uv: [f32; 2],
    pub gain: f32,
    pub split_or_alpha: f32,
    pub threshold: f32,
    pub checker_size: f32,
    pub channel_mode: u32,
    pub flags: u32,
}

const _: () = assert!(core::mem::size_of::<GpuCompareDiffParams>() == 64);
const _: () = assert!(core::mem::align_of::<GpuCompareDiffParams>() == 16);

impl GpuCompareDiffParams {
    pub const STRIDE: usize = core::mem::size_of::<Self>();
}

pub const SPATIAL_CLIP_MODE_NONE: u32 = 0;
pub const SPATIAL_CLIP_MODE_LINEAR_BAND: u32 = 1;
pub const SPATIAL_CLIP_MODE_RADIAL_WEDGE: u32 = 2;

pub const SPATIAL_CLIP_FLAG_LOWER_OPEN: u32 = 1 << 0;
pub const SPATIAL_CLIP_FLAG_UPPER_OPEN: u32 = 1 << 1;
pub const SPATIAL_CLIP_FLAG_ANTI_ALIAS: u32 = 1 << 2;
pub const SPATIAL_CLIP_FLAG_NORMALIZED_RECT: u32 = 1 << 3;

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuSpatialClipParams {
    pub mode: u32,
    pub flags: u32,
    pub feather_px: f32,
    pub _pad0: u32,
    pub rect_origin: [f32; 2],
    pub rect_size: [f32; 2],
    pub origin_or_center: [f32; 2],
    pub dir_or_bounds: [f32; 2],
    pub band_range: [f32; 2],
    pub _reserved: [u32; 2],
}

const _: () = assert!(core::mem::size_of::<GpuSpatialClipParams>() == 64);
const _: () = assert!(core::mem::align_of::<GpuSpatialClipParams>() == 16);

impl GpuSpatialClipParams {
    pub const STRIDE: usize = core::mem::size_of::<Self>();
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExternalTextureFilter {
    #[default]
    Bilinear = 0,
    Nearest = 1,
    Trilinear = 2,
    Bicubic = 3,
    Mitchell = 4,
    Lanczos2 = 5,
    Lanczos3 = 6,
}

impl ExternalTextureFilter {
    #[allow(non_upper_case_globals)]
    pub const Linear: Self = Self::Bilinear;

    #[inline]
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Nearest,
            2 => Self::Trilinear,
            3 => Self::Bicubic,
            4 => Self::Mitchell,
            5 => Self::Lanczos2,
            6 => Self::Lanczos3,
            _ => Self::Bilinear,
        }
    }

    #[inline]
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    #[must_use]
    pub const fn is_shader_reconstructed(self) -> bool {
        matches!(
            self,
            Self::Bicubic | Self::Mitchell | Self::Lanczos2 | Self::Lanczos3
        )
    }
}

pub const GRADIENT_FLAG_DIRECT_RGBA: u32 = 1 << 0;
pub const GRADIENT_FLAG_MIRRORED: u32 = 1 << 1;
pub const GRADIENT_MIRRORED: u32 = GRADIENT_FLAG_MIRRORED;

pub const TRIANGLE_EDGE_AA_0: u32 = 1 << 0;
pub const TRIANGLE_EDGE_AA_1: u32 = 1 << 1;
pub const TRIANGLE_EDGE_AA_2: u32 = 1 << 2;
pub const TRIANGLE_EDGE_AA_ALL: u32 = TRIANGLE_EDGE_AA_0 | TRIANGLE_EDGE_AA_1 | TRIANGLE_EDGE_AA_2;

#[inline]
#[must_use]
pub const fn pack_rgba8(rgba: [u8; 4]) -> u32 {
    (rgba[0] as u32) | ((rgba[1] as u32) << 8) | ((rgba[2] as u32) << 16) | ((rgba[3] as u32) << 24)
}

#[inline]
#[must_use]
pub const fn unpack_rgba8(packed: u32) -> [u8; 4] {
    [
        (packed & 0xFF) as u8,
        ((packed >> 8) & 0xFF) as u8,
        ((packed >> 16) & 0xFF) as u8,
        ((packed >> 24) & 0xFF) as u8,
    ]
}

#[inline]
#[must_use]
pub fn interpolate_gradient_premultiplied(c0: [f32; 4], c1: [f32; 4], t: f32) -> [f32; 4] {
    let u = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let inv = 1.0 - u;
    let p0 = [c0[0] * c0[3], c0[1] * c0[3], c0[2] * c0[3], c0[3]];
    let p1 = [c1[0] * c1[3], c1[1] * c1[3], c1[2] * c1[3], c1[3]];
    let pm = [
        p0[0] * inv + p1[0] * u,
        p0[1] * inv + p1[1] * u,
        p0[2] * inv + p1[2] * u,
        p0[3] * inv + p1[3] * u,
    ];
    if pm[3] > 1e-6 {
        [pm[0] / pm[3], pm[1] / pm[3], pm[2] / pm[3], pm[3]]
    } else {
        [0.0, 0.0, 0.0, pm[3]]
    }
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuPayload {
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub p2: [f32; 2],
    pub line_width: f32,
    pub extra: u32,
    pub flags: u32,
    pub _reserved: [u32; 3],
}

impl GpuPayload {
    #[must_use]
    pub fn curve(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], line_width: f32) -> Self {
        Self {
            p0,
            p1,
            p2,
            line_width,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        }
    }

    #[must_use]
    pub fn arc(
        center: [f32; 2],
        radius: f32,
        start_angle: f32,
        sweep_angle: f32,
        line_width: f32,
    ) -> Self {
        let mid_angle = start_angle + sweep_angle * 0.5;
        let half_aperture = (sweep_angle.abs() * 0.5).min(std::f32::consts::PI);
        Self {
            p0: center,
            p1: [radius, line_width],
            p2: [mid_angle, half_aperture],
            line_width,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        }
    }

    #[must_use]
    pub fn gradient_linear(
        from: [f32; 2],
        to: [f32; 2],
        token0: u32,
        token1: u32,
        exponent: f32,
    ) -> Self {
        Self::gradient(from, to, token0, token1, exponent)
    }

    #[must_use]
    pub fn gradient_radial(
        center: [f32; 2],
        radius: [f32; 2],
        token0: u32,
        token1: u32,
        exponent: f32,
    ) -> Self {
        Self::gradient(center, radius, token0, token1, exponent)
    }

    fn gradient(p0: [f32; 2], p1: [f32; 2], token0: u32, token1: u32, exponent: f32) -> Self {
        let packed = (token0 & 0xFFFF) | ((token1 & 0xFFFF) << 16);
        Self {
            p0,
            p1,
            p2: [f32::from_bits(packed), exponent],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        }
    }

    #[must_use]
    pub fn gradient_tokens(&self) -> (u32, u32) {
        let packed = self.p2[0].to_bits();
        (packed & 0xFFFF, packed >> 16)
    }

    #[must_use]
    pub fn gradient_exponent(&self) -> f32 {
        self.p2[1]
    }

    #[must_use]
    pub fn gradient_linear_rgba(
        from: [f32; 2],
        to: [f32; 2],
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
    ) -> Self {
        Self::gradient_rgba(from, to, start_rgba, end_rgba, exponent)
    }

    #[must_use]
    pub fn gradient_radial_rgba(
        center: [f32; 2],
        radius: [f32; 2],
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
    ) -> Self {
        Self::gradient_rgba(center, radius, start_rgba, end_rgba, exponent)
    }

    fn gradient_rgba(
        p0: [f32; 2],
        p1: [f32; 2],
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
    ) -> Self {
        Self {
            p0,
            p1,
            p2: [0.0, exponent],
            line_width: 0.0,
            extra: pack_rgba8(start_rgba),
            flags: GRADIENT_FLAG_DIRECT_RGBA,
            _reserved: [pack_rgba8(end_rgba), 0, 0],
        }
    }

    #[must_use]
    pub fn gradient_linear_mirrored(
        from: [f32; 2],
        to: [f32; 2],
        token0: u32,
        token1: u32,
        exponent: f32,
    ) -> Self {
        Self::gradient_linear(from, to, token0, token1, exponent).with_gradient_mirrored()
    }

    #[must_use]
    pub fn gradient_linear_rgba_mirrored(
        from: [f32; 2],
        to: [f32; 2],
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
    ) -> Self {
        Self::gradient_linear_rgba(from, to, start_rgba, end_rgba, exponent)
            .with_gradient_mirrored()
    }

    #[must_use]
    pub const fn with_gradient_mirrored(mut self) -> Self {
        self.flags |= GRADIENT_FLAG_MIRRORED;
        self
    }

    #[must_use]
    pub const fn is_mirrored_gradient(&self) -> bool {
        (self.flags & GRADIENT_FLAG_MIRRORED) != 0
    }

    #[must_use]
    pub const fn is_direct_rgba_gradient(&self) -> bool {
        (self.flags & GRADIENT_FLAG_DIRECT_RGBA) != 0
    }

    #[must_use]
    pub const fn gradient_rgba_stops(&self) -> Option<([u8; 4], [u8; 4])> {
        if self.is_direct_rgba_gradient() {
            Some((unpack_rgba8(self.extra), unpack_rgba8(self._reserved[0])))
        } else {
            None
        }
    }

    #[must_use]
    pub fn checkerboard(
        origin_offset: [f32; 2],
        cell_size: f32,
        color_a: [u8; 4],
        color_b: [u8; 4],
    ) -> Self {
        let clamped_cell = if cell_size.is_finite() {
            cell_size.max(1.0)
        } else {
            8.0
        };
        Self {
            p0: origin_offset,
            p1: [clamped_cell, 0.0],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: pack_rgba8(color_a),
            flags: pack_rgba8(color_b),
            _reserved: [0; 3],
        }
    }

    #[must_use]
    pub fn triangle(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], exterior_edge_mask: u32) -> Self {
        Self {
            p0,
            p1,
            p2,
            line_width: 0.0,
            extra: 0,
            flags: exterior_edge_mask & TRIANGLE_EDGE_AA_ALL,
            _reserved: [0; 3],
        }
    }

    #[must_use]
    pub const fn image_with_channel(
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        channel_mask: ImageChannelMask,
        enable_alpha: bool,
    ) -> Self {
        Self::image_sampled(
            uv_min,
            uv_max,
            channel_mask,
            enable_alpha,
            ExternalTextureFilter::Bilinear,
            false,
        )
    }

    #[must_use]
    pub const fn image_sampled(
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        channel_mask: ImageChannelMask,
        enable_alpha: bool,
        filter: ExternalTextureFilter,
        halo_uv: bool,
    ) -> Self {
        let flags = (channel_mask as u32 & 0x7)
            | if enable_alpha {
                0
            } else {
                IMAGE_FLAG_DISABLE_ALPHA
            }
            | ((filter.as_u8() as u32 & 0x7) << IMAGE_FILTER_SHIFT)
            | if halo_uv { IMAGE_FLAG_HALO_UV } else { 0 };
        Self {
            p0: uv_min,
            p1: uv_max,
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags,
            _reserved: [0; 3],
        }
    }

    #[inline]
    #[must_use]
    pub const fn image_filter(&self) -> ExternalTextureFilter {
        ExternalTextureFilter::from_u8(
            ((self.flags & IMAGE_FILTER_MASK) >> IMAGE_FILTER_SHIFT) as u8,
        )
    }

    #[inline]
    #[must_use]
    pub const fn image_has_halo_uv(&self) -> bool {
        (self.flags & IMAGE_FLAG_HALO_UV) != 0
    }

    #[inline]
    #[must_use]
    pub const fn with_image_rotate_ccw90(mut self, rotate_ccw90: bool) -> Self {
        if rotate_ccw90 {
            self.flags |= IMAGE_FLAG_ROTATE_CCW90;
        } else {
            self.flags &= !IMAGE_FLAG_ROTATE_CCW90;
        }
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_rotate_ccw90(&self) -> bool {
        (self.flags & IMAGE_FLAG_ROTATE_CCW90) != 0
    }

    #[inline]
    #[must_use]
    pub const fn with_image_address_mode(
        mut self,
        mode: crate::pipeline::TextureAddressMode,
    ) -> Self {
        let bits = (mode.as_u8() as u32 & 0x3) << IMAGE_ADDRESS_MODE_SHIFT;
        self.flags = (self.flags & !IMAGE_ADDRESS_MODE_MASK) | bits;
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_address_mode(&self) -> crate::pipeline::TextureAddressMode {
        crate::pipeline::TextureAddressMode::from_u8(
            ((self.flags & IMAGE_ADDRESS_MODE_MASK) >> IMAGE_ADDRESS_MODE_SHIFT) as u8,
        )
    }

    #[inline]
    #[must_use]
    pub const fn with_image_linear_input(mut self, linear_input: bool) -> Self {
        if linear_input {
            self.flags |= IMAGE_FLAG_LINEAR_INPUT;
        } else {
            self.flags &= !IMAGE_FLAG_LINEAR_INPUT;
        }
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_linear_input(&self) -> bool {
        (self.flags & IMAGE_FLAG_LINEAR_INPUT) != 0
    }

    #[inline]
    #[must_use]
    pub const fn with_image_linear_source(mut self, linear_source: bool) -> Self {
        if linear_source {
            self.flags |= IMAGE_FLAG_LINEAR_SOURCE;
        } else {
            self.flags &= !IMAGE_FLAG_LINEAR_SOURCE;
        }
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_linear_source(&self) -> bool {
        (self.flags & IMAGE_FLAG_LINEAR_SOURCE) != 0
    }

    #[inline]
    #[must_use]
    pub const fn with_image_inspector_params(
        mut self,
        range_min: f32,
        range_max: f32,
        exposure_ev: f32,
        gamma: f32,
        mip_level: f32,
    ) -> Self {
        self.flags |= IMAGE_FLAG_INSPECTOR_PARAMS;
        self.p2 = [range_min, range_max];
        self.line_width = exposure_ev;
        self.extra = gamma.to_bits();
        self._reserved[0] = mip_level.to_bits();
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_has_inspector_params(&self) -> bool {
        (self.flags & IMAGE_FLAG_INSPECTOR_PARAMS) != 0
    }

    #[inline]
    #[must_use]
    pub const fn image_inspector_range(&self) -> (f32, f32) {
        (self.p2[0], self.p2[1])
    }

    #[inline]
    #[must_use]
    pub const fn image_inspector_exposure(&self) -> f32 {
        self.line_width
    }

    #[inline]
    #[must_use]
    pub const fn image_inspector_gamma(&self) -> f32 {
        f32::from_bits(self.extra)
    }

    #[inline]
    #[must_use]
    pub const fn image_inspector_mip_level(&self) -> f32 {
        f32::from_bits(self._reserved[0])
    }

    #[inline]
    #[must_use]
    pub const fn with_image_subrect_tiling(
        mut self,
        tile_uv0: [f32; 2],
        tile_uv1: [f32; 2],
    ) -> Self {
        self.flags = (self.flags & !IMAGE_FLAG_INSPECTOR_PARAMS) | IMAGE_FLAG_SUBRECT_TILE;
        self.p2 = tile_uv0;
        self.line_width = tile_uv1[0];
        self.extra = tile_uv1[1].to_bits();
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_subrect_tiling(&self) -> Option<([f32; 2], [f32; 2])> {
        if (self.flags & IMAGE_FLAG_SUBRECT_TILE) != 0 {
            Some((self.p2, [self.line_width, f32::from_bits(self.extra)]))
        } else {
            None
        }
    }

    #[inline]
    #[must_use]
    pub const fn with_extended_inspector_idx(mut self, idx: u32) -> Self {
        self.flags |= IMAGE_FLAG_EXTENDED_INSPECTOR;
        self._reserved[1] = idx;
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_has_extended_inspector(&self) -> bool {
        (self.flags & IMAGE_FLAG_EXTENDED_INSPECTOR) != 0
    }

    #[inline]
    #[must_use]
    pub const fn image_extended_inspector_idx(&self) -> Option<u32> {
        if (self.flags & IMAGE_FLAG_EXTENDED_INSPECTOR) != 0 {
            Some(self._reserved[1])
        } else {
            None
        }
    }

    #[inline]
    #[must_use]
    pub const fn with_compare_diff_idx(mut self, idx: u32) -> Self {
        self.flags |= IMAGE_FLAG_COMPARE_DIFF;
        self._reserved[2] = idx;
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_has_compare_diff(&self) -> bool {
        (self.flags & IMAGE_FLAG_COMPARE_DIFF) != 0
    }

    #[inline]
    #[must_use]
    pub const fn image_compare_diff_idx(&self) -> Option<u32> {
        if (self.flags & IMAGE_FLAG_COMPARE_DIFF) != 0 {
            Some(self._reserved[2])
        } else {
            None
        }
    }

    #[inline]
    #[must_use]
    pub const fn with_image_transparent_border(mut self, enable: bool) -> Self {
        if enable {
            self.flags |= IMAGE_FLAG_TRANSPARENT_BORDER;
        } else {
            self.flags &= !IMAGE_FLAG_TRANSPARENT_BORDER;
        }
        self
    }

    #[inline]
    #[must_use]
    pub const fn image_transparent_border(&self) -> bool {
        (self.flags & IMAGE_FLAG_TRANSPARENT_BORDER) != 0
    }

    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn procedural_grid(
        origin_offset: [f32; 2],
        minor_spacing: f32,
        major_spacing: f32,
        minor_line_width: f32,
        major_line_width: f32,
        minor_rgba: [u8; 4],
        major_rgba: [u8; 4],
    ) -> Self {
        Self::procedural_grid_ex(
            origin_offset,
            minor_spacing,
            major_spacing,
            minor_line_width,
            major_line_width,
            minor_rgba,
            major_rgba,
            0.0,
            0,
        )
    }

    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn procedural_grid_ex(
        origin_offset: [f32; 2],
        minor_spacing: f32,
        major_spacing: f32,
        minor_line_width: f32,
        major_line_width: f32,
        minor_rgba: [u8; 4],
        major_rgba: [u8; 4],
        rotation_rad: f32,
        mode: u32,
    ) -> Self {
        Self {
            p0: origin_offset,
            p1: [minor_spacing, major_spacing],
            p2: [minor_line_width, major_line_width],
            line_width: rotation_rad,
            extra: pack_rgba8(minor_rgba),
            flags: pack_rgba8(major_rgba),
            _reserved: [mode, 0, 0],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct DrawIndirectCommand {
    pub vertex_count: u32,
    pub instance_count: u32,
    pub first_vertex: u32,
    pub first_instance: u32,
}

impl DrawIndirectCommand {
    #[must_use]
    pub const fn new(instance_count: u32, first_instance: u32) -> Self {
        Self {
            vertex_count: 4,
            instance_count,
            first_vertex: 0,
            first_instance,
        }
    }
}

#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct PrimFlags(pub u16);

impl PrimFlags {
    pub const EMPTY: Self = Self(0);
    pub const SUB_ELEMENT_MASK: Self = Self(0b111);
    pub const DARK_BG: Self = Self(1 << 3);
    pub const MSDF: Self = Self(1 << 4);
    pub const ELLIPSIS: Self = Self(1 << 5);
    pub const SUBPIXEL: Self = Self(1 << 6);
    pub const OPAQUE_SURFACE: Self = Self(1 << 7);
    pub const GRADIENT_LINEAR: Self = Self(1 << 8);
    pub const GRADIENT_RADIAL: Self = Self(1 << 9);
    pub const INNER_SHADOW: Self = Self(1 << 10);
    pub const NO_AA: Self = Self(1 << 11);
    pub const DIRECT_RGBA_FILL: Self = Self(1 << 12);
    pub const DIRECT_RGBA_BORDER: Self = Self(1 << 13);
    pub const CHECKERBOARD: Self = Self(1 << 14);
    pub const CORNER_EXEMPT: Self = Self(1 << 15);

    pub const GRADIENT_ANY: Self = Self(Self::GRADIENT_LINEAR.0 | Self::GRADIENT_RADIAL.0);

    #[inline]
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn with_sub(sub: SubElement, extra: Self) -> Self {
        Self((sub as u16) | extra.0)
    }

    #[must_use]
    pub const fn sub_element(self) -> u8 {
        (self.0 & Self::SUB_ELEMENT_MASK.0) as u8
    }
}

impl core::ops::BitOr for PrimFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct PushConstants {
    pub frame: FramePushConstants,
    pub prim_count: u32,
    pub digit: u32,
    pub block_count: u32,
    pub aux: u32,
    pub scratch_bda: u64,
    pub scratch_bda2: u64,
    pub scratch_bda3: u64,
    pub scratch_bda4: u64,
    pub scratch_bda5: u64,
}

const _: () = assert!(core::mem::size_of::<PushConstants>() == 128);

impl PushConstants {
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;

    #[must_use]
    pub fn from_frame(frame: FramePushConstants) -> Self {
        Self {
            frame,
            ..Default::default()
        }
    }

    #[must_use]
    pub fn from_frame_with_inspector(frame: FramePushConstants, inspector_params_bda: u64) -> Self {
        Self {
            frame,
            scratch_bda5: inspector_params_bda,
            ..Default::default()
        }
    }

    #[must_use]
    pub fn from_frame_with_exploded(
        frame: FramePushConstants,
        exploded_params_bda: u64,
        inspector_params_bda: u64,
    ) -> Self {
        Self {
            frame,
            scratch_bda: exploded_params_bda,
            scratch_bda5: inspector_params_bda,
            ..Default::default()
        }
    }

    #[must_use]
    pub fn from_frame_with_inspector_and_compare(
        frame: FramePushConstants,
        inspector_params_bda: u64,
        compare_diff_params_bda: u64,
    ) -> Self {
        Self {
            frame,
            scratch_bda4: compare_diff_params_bda,
            scratch_bda5: inspector_params_bda,
            ..Default::default()
        }
    }

    #[must_use]
    pub fn from_frame_with_exploded_and_compare(
        frame: FramePushConstants,
        exploded_params_bda: u64,
        inspector_params_bda: u64,
        compare_diff_params_bda: u64,
    ) -> Self {
        Self {
            frame,
            scratch_bda: exploded_params_bda,
            scratch_bda4: compare_diff_params_bda,
            scratch_bda5: inspector_params_bda,
            ..Default::default()
        }
    }

    #[must_use]
    pub const fn with_opaque_theme_lut(mut self, opaque_theme_lut_bda: u64) -> Self {
        self.scratch_bda2 = opaque_theme_lut_bda;
        self
    }

    #[must_use]
    pub const fn with_spatial_clip_params(mut self, spatial_clip_params_bda: u64) -> Self {
        self.scratch_bda3 = spatial_clip_params_bda;
        self
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BlurPush {
    pub uv_rect: [f32; 4],
    pub dst_size: [f32; 2],
    pub radius: f32,
    pub iteration: u32,
}

impl BlurPush {
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BackdropCompositePush {
    pub rect: [f32; 4],
    pub radii: [f32; 4],
    pub tint_color: [f32; 4],
    pub params: [f32; 4],
    pub extra: [f32; 4],
}

impl BackdropCompositePush {
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SrgbPremulResolvePush {
    pub nominal_backdrop_linear: [f32; 4],
}

impl SrgbPremulResolvePush {
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct GpuScatterPatch {
    pub dst_offset: u32,
    pub src_offset: u32,
    pub len: u32,
    pub _pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct SortedEntry {
    pub key: u64,
    pub index: u32,
    pub _pad: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, offset_of, size_of};

    #[test]
    fn push_constants_fit_one_block() {
        assert_eq!(size_of::<FramePushConstants>(), 72);
        assert_eq!(align_of::<FramePushConstants>(), 8);
        assert_eq!(FramePushConstants::SIZE, 72);
    }

    #[test]
    fn push_constant_offsets_are_pinned() {
        assert_eq!(offset_of!(FramePushConstants, primitives_bda), 0);
        assert_eq!(offset_of!(FramePushConstants, transforms_bda), 8);
        assert_eq!(offset_of!(FramePushConstants, clips_bda), 16);
        assert_eq!(offset_of!(FramePushConstants, theme_lut_bda), 24);
        assert_eq!(offset_of!(FramePushConstants, payloads_bda), 32);
        assert_eq!(offset_of!(FramePushConstants, camera_chunk), 40);
        assert_eq!(offset_of!(FramePushConstants, camera_local), 48);
        assert_eq!(offset_of!(FramePushConstants, viewport_size), 56);
        assert_eq!(offset_of!(PushConstants, scratch_bda2), 96);
        assert_eq!(PrimFlags::OPAQUE_SURFACE.bits(), 1 << 7);
    }

    #[test]
    fn push_constants_with_opaque_theme_lut_preserves_other_slots() {
        let frame = FramePushConstants {
            theme_lut_bda: 0x1000,
            ..Default::default()
        };
        let pc = PushConstants::from_frame_with_inspector_and_compare(frame, 0x5000, 0x4000)
            .with_opaque_theme_lut(0x2000);
        assert_eq!(size_of::<PushConstants>(), 128);
        assert_eq!(pc.frame.theme_lut_bda, 0x1000);
        assert_eq!(pc.scratch_bda2, 0x2000);
        assert_eq!(pc.scratch_bda4, 0x4000);
        assert_eq!(pc.scratch_bda5, 0x5000);
        assert_eq!(pc.with_opaque_theme_lut(0).scratch_bda2, 0);
    }

    #[test]
    fn primitive_is_one_cache_line() {
        assert_eq!(size_of::<GpuPrimitiveInstance>(), PRIMITIVE_STRIDE);
        assert_eq!(align_of::<GpuPrimitiveInstance>(), 64);
        assert_eq!(offset_of!(GpuPrimitiveInstance, chunk_id), 0);
        assert_eq!(offset_of!(GpuPrimitiveInstance, local_pos), 8);
        assert_eq!(offset_of!(GpuPrimitiveInstance, size), 16);
        assert_eq!(offset_of!(GpuPrimitiveInstance, corner_radii), 24);
        assert_eq!(offset_of!(GpuPrimitiveInstance, border_width), 32);
        assert_eq!(offset_of!(GpuPrimitiveInstance, shadow_blur), 34);
        assert_eq!(offset_of!(GpuPrimitiveInstance, transform_idx), 36);
        assert_eq!(offset_of!(GpuPrimitiveInstance, clip_idx), 40);
        assert_eq!(offset_of!(GpuPrimitiveInstance, fill_token_or_uv), 44);
        assert_eq!(offset_of!(GpuPrimitiveInstance, border_token_or_tex), 48);
        assert_eq!(offset_of!(GpuPrimitiveInstance, prim_type_and_flags), 52);
        assert_eq!(offset_of!(GpuPrimitiveInstance, z_and_opacity), 56);
        assert_eq!(offset_of!(GpuPrimitiveInstance, extra_payload_idx), 60);
    }

    #[test]
    fn arrays_of_primitives_are_tightly_packed() {
        let mut v = vec![GpuPrimitiveInstance::default(); 16];
        for (i, p) in v.iter_mut().enumerate() {
            p.local_pos = [i as f32, 0.0];
        }
        let bytes: &[u8] = bytemuck::cast_slice(&v);
        assert_eq!(bytes.len(), 16 * PRIMITIVE_STRIDE);
        let off = 3 * PRIMITIVE_STRIDE + 8;
        assert_eq!(
            f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()),
            3.0
        );
    }

    #[test]
    fn type_and_blend_packing_round_trips() {
        let w = GpuPrimitiveInstance::pack_type(PrimType::Curve, BlendMode::Additive, 0xbeef);
        assert_eq!(
            GpuPrimitiveInstance::unpack_type(w),
            (PrimType::Curve, BlendMode::Additive, 0xbeef)
        );

        let p = GpuPrimitiveInstance {
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Replace,
                PrimFlags::DIRECT_RGBA_FILL.bits(),
            ),
            ..Default::default()
        }
        .with_corner_n(unbound_math::CORNER_N_IOS_SQUIRCLE)
        .with_corner_exempt();
        assert_eq!(p.prim_type(), PrimType::RoundedRect);
        assert_eq!(p.blend_mode(), BlendMode::Replace);
        assert_eq!(p.corner_curve_code(), 3);
        assert!((p.corner_n() - unbound_math::CORNER_N_IOS_SQUIRCLE).abs() < 1e-6);
        assert!(p.is_corner_exempt());
        assert_eq!(
            GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags),
            (
                PrimType::RoundedRect,
                BlendMode::Replace,
                PrimFlags::DIRECT_RGBA_FILL.bits() | PrimFlags::CORNER_EXEMPT.bits(),
            )
        );
        assert_eq!(p.prim_type_and_flags & (1u32 << 31), 1u32 << 31);

        let def = GpuPrimitiveInstance::default();
        assert_eq!(def.corner_curve_code(), 0);
        assert!((def.corner_n() - CORNER_N_ROUND).abs() < 1e-6);
        assert!(!def.is_corner_exempt());
    }

    #[test]
    fn opacity_and_depth_pack_without_crosstalk() {
        let p = GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(0xabcd, 0.5),
            ..Default::default()
        };
        assert_eq!(p.depth_u16(), 0xabcd);
        assert!((p.opacity() - 0.5).abs() < 2e-5);
        assert!((p.depth() - 0.670_58).abs() < 1e-3);
    }

    #[test]
    fn opacity_clamps() {
        assert_eq!(
            GpuPrimitiveInstance::pack_z_opacity(0, 4.0) & 0xffff,
            0xffff
        );
        assert_eq!(GpuPrimitiveInstance::pack_z_opacity(0, -1.0) & 0xffff, 0);
    }

    #[test]
    fn animation_bit_does_not_alias_the_index() {
        let mut p = GpuPrimitiveInstance {
            transform_idx: 1234,
            ..Default::default()
        };
        assert!(!p.is_animated());
        assert_eq!(p.transform_index(), 1234);
        p.transform_idx |= TRANSFORM_ANIMATED_BIT;
        assert!(p.is_animated());
        assert_eq!(p.transform_index(), 1234);
    }

    #[test]
    fn radii_and_border_round_trip_through_f16() {
        let mut p = GpuPrimitiveInstance::default();
        p.set_radii([4.0, 8.0, 12.0, 16.0]);
        assert_eq!(p.radii(), [4.0, 8.0, 12.0, 16.0]);
        p.set_border_width(1.0);
        assert_eq!(p.border_width(), 1.0);
        p.set_shadow_blur(24.0);
        assert_eq!(p.shadow_blur(), 24.0);
    }

    #[test]
    fn clip_node_is_16_byte_aligned_and_80_bytes() {
        assert_eq!(size_of::<GpuClipNode>(), 80);
        assert_eq!(align_of::<GpuClipNode>(), 16);
        let c = GpuClipNode::from_aabb([0.0, 0.0, 10.0, 10.0]);
        assert_eq!(c.corner_n, [CORNER_N_ROUND, CORNER_N_ROUND]);
        assert_eq!(c._pad, [0, 0]);
        assert!(!c.is_empty());
        assert!(GpuClipNode::from_aabb([10.0, 0.0, 0.0, 10.0]).is_empty());

        let custom = c.with_corner_n(0, 3.0).with_corner_n(1, f32::NAN);
        assert!((custom.corner_n[0] - 3.0).abs() < 1e-6);
        assert!((custom.corner_n[1] - CORNER_N_ROUND).abs() < 1e-6);
    }

    #[test]
    fn clip_node_layout_matches_the_shader_struct() {
        assert_eq!(offset_of!(GpuClipNode, aabb_clip), 0);
        assert_eq!(offset_of!(GpuClipNode, rounded_clip_0), 16);
        assert_eq!(offset_of!(GpuClipNode, rounded_clip_1), 32);
        assert_eq!(offset_of!(GpuClipNode, radii_0), 48);
        assert_eq!(offset_of!(GpuClipNode, radii_1), 56);
        assert_eq!(offset_of!(GpuClipNode, corner_n), 64);
        assert_eq!(offset_of!(GpuClipNode, _pad), 72);
        assert_eq!(size_of::<[u16; 4]>(), 8);
    }

    #[test]
    fn shader_clip_node_member_order_matches_the_rust_struct() {
        let slang = include_str!("../shaders/common.slang");
        let start = slang
            .find("public struct ClipNode {")
            .expect("common.slang must declare `public struct ClipNode`");
        let body = slang
            .get(start..)
            .expect("`struct ClipNode` offset must be a UTF-8 boundary");
        let (_, body) = body.split_once('{').expect("`struct ClipNode` must open");
        let (body, _) = body
            .split_once('}')
            .expect("`struct ClipNode` must be closed");

        let members: Vec<&str> = body
            .lines()
            .filter_map(|line| {
                let line = line.split("//").next().unwrap_or("").trim();
                let line = line.strip_prefix("public ").unwrap_or(line).trim();
                let mut parts = line.split_whitespace();
                let ty = parts.next()?;
                parts.next()?;
                Some(ty)
            })
            .collect();
        assert_eq!(
            members,
            vec![
                "float4", "float4", "float4", "uint2", "uint2", "float2", "uint2"
            ],
            "the shader's ClipNode member order changed; mirror it in `GpuClipNode`"
        );

        let mut offset = 0usize;
        let mut offsets = Vec::new();
        for ty in &members {
            let (align, size) = match *ty {
                "float4" => (16usize, 16usize),
                "float2" | "uint2" => (8, 8),
                other => panic!("unhandled Slang type `{other}` in ClipNode"),
            };
            offset = (offset + align - 1) & !(align - 1);
            offsets.push(offset);
            offset += size;
        }
        assert_eq!(offsets, vec![0, 16, 32, 48, 56, 64, 72]);
        assert_eq!(offset, 80, "the shader's ClipNode must stay 80 bytes");
    }

    #[test]
    fn transform_is_32_bytes_and_round_trips() {
        assert_eq!(size_of::<GpuTransform>(), 32);
        assert_eq!(align_of::<GpuTransform>(), 16);
        let m = unbound_math::Affine2::around(
            unbound_math::Vec2::new(4.0, 4.0),
            unbound_math::Vec2::new(2.0, 2.0),
            0.5,
            unbound_math::Vec2::new(1.0, 0.0),
        );
        let t = GpuTransform::from_affine(m);
        assert_eq!(t.to_affine(), m);
        assert!(GpuTransform::default().is_identity());
    }

    #[test]
    fn affine_around_non_zero_origin_90_180_270_and_flips() {
        use core::f32::consts::{FRAC_PI_2, PI};
        let origin_rel = unbound_math::Vec2::new(250.0, 180.0);
        let size = unbound_math::Vec2::new(100.0, 60.0);
        let pivot = origin_rel + size * 0.5;
        let angles = [0.0_f32, FRAC_PI_2, PI, 3.0 * FRAC_PI_2];
        let flips = [(false, false), (true, false), (false, true), (true, true)];

        for &angle in &angles {
            for &(fx, fy) in &flips {
                let scale = unbound_math::Vec2::new(
                    if fx { -1.0 } else { 1.0 },
                    if fy { -1.0 } else { 1.0 },
                );
                let affine =
                    unbound_math::Affine2::around(pivot, scale, angle, unbound_math::Vec2::ZERO);
                let gpu = GpuTransform::from_affine(affine);
                let m = gpu.linear;
                let trans = unbound_math::Vec2::new(gpu.translation[0], gpu.translation[1]);

                let mul_m = |v: unbound_math::Vec2| {
                    unbound_math::Vec2::new(m[0] * v.x + m[2] * v.y, m[1] * v.x + m[3] * v.y)
                };
                let eff_origin = mul_m(origin_rel) + trans;

                let local_center = size * 0.5;
                let world_center = eff_origin + mul_m(local_center);
                assert!(
                    (world_center.x - pivot.x).abs() < 1e-4
                        && (world_center.y - pivot.y).abs() < 1e-4,
                    "center mismatch for angle={angle}, flip=({fx},{fy}): {world_center:?} vs {pivot:?}"
                );

                let det = m[0] * m[3] - m[1] * m[2];
                assert!(det.abs() > 0.5);
                let inv_det = 1.0 / det;
                let mul_inv_m = |v: unbound_math::Vec2| {
                    unbound_math::Vec2::new(
                        (m[3] * v.x - m[2] * v.y) * inv_det,
                        (-m[1] * v.x + m[0] * v.y) * inv_det,
                    )
                };
                for local in [
                    unbound_math::Vec2::ZERO,
                    unbound_math::Vec2::new(size.x, 0.0),
                    unbound_math::Vec2::new(0.0, size.y),
                    size,
                ] {
                    let p_rel = eff_origin + mul_m(local);
                    let expected = affine.apply(origin_rel + local);
                    assert!((p_rel.x - expected.x).abs() < 1e-4);
                    assert!((p_rel.y - expected.y).abs() < 1e-4);
                    let recovered = mul_inv_m(p_rel - eff_origin);
                    assert!((recovered.x - local.x).abs() < 1e-4);
                    assert!((recovered.y - local.y).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn payload_is_48_bytes() {
        assert_eq!(size_of::<GpuPayload>(), 48);
        assert_eq!(align_of::<GpuPayload>(), 16);
    }

    #[test]
    fn draw_command_matches_vulkan_layout() {
        assert_eq!(size_of::<DrawIndirectCommand>(), 16);
        let c = DrawIndirectCommand::new(7, 42);
        assert_eq!(c.vertex_count, 4);
        assert_eq!(c.instance_count, 7);
        assert_eq!(c.first_instance, 42);
    }

    #[test]
    fn pass_layer_and_prim_type_normalise_unknowns() {
        assert_eq!(PrimType::from_u8(99), PrimType::RoundedRect);
        assert_eq!(BlendMode::from_u8(9), BlendMode::Normal);
        assert_eq!(PassLayer::from_u8(77), PassLayer::Overlay);
        assert_eq!(PassLayer::portal(0), PassLayer::from_u8(2));
        assert_eq!(PassLayer::portal(253), PassLayer::from_u8(255));
        assert_eq!(PassLayer::portal(254), PassLayer::Debug);
        assert!(PrimType::Glyph.is_text());
        assert!(!PrimType::Image.is_text());
    }

    #[test]
    fn push_constants_are_exactly_128_bytes() {
        assert_eq!(size_of::<PushConstants>(), 128);
        assert_eq!(PushConstants::SIZE, 128);
        assert_eq!(offset_of!(PushConstants, frame), 0);
        assert_eq!(offset_of!(PushConstants, prim_count), 72);
        assert_eq!(offset_of!(PushConstants, digit), 76);
        assert_eq!(offset_of!(PushConstants, block_count), 80);
        assert_eq!(offset_of!(PushConstants, aux), 84);
        assert_eq!(offset_of!(PushConstants, scratch_bda), 88);
        assert_eq!(offset_of!(PushConstants, scratch_bda4), 112);
        assert_eq!(offset_of!(PushConstants, scratch_bda5), 120);
    }

    #[test]
    fn gpu_inspector_params_is_64_bytes_aligned_16() {
        assert_eq!(size_of::<GpuInspectorParams>(), 64);
        assert_eq!(align_of::<GpuInspectorParams>(), 16);
        assert_eq!(GpuInspectorParams::STRIDE, 64);
        assert_eq!(offset_of!(GpuInspectorParams, tone_map_op), 0);
        assert_eq!(offset_of!(GpuInspectorParams, channel_mode), 4);
        assert_eq!(offset_of!(GpuInspectorParams, alpha_mode), 8);
        assert_eq!(offset_of!(GpuInspectorParams, normal_mode), 12);
        assert_eq!(offset_of!(GpuInspectorParams, exposure_ev), 16);
        assert_eq!(offset_of!(GpuInspectorParams, gamma), 20);
        assert_eq!(offset_of!(GpuInspectorParams, reinhard_white_point), 24);
        assert_eq!(offset_of!(GpuInspectorParams, mip_level), 28);
        assert_eq!(offset_of!(GpuInspectorParams, range_min), 32);
        assert_eq!(offset_of!(GpuInspectorParams, range_max), 36);
        assert_eq!(offset_of!(GpuInspectorParams, overexposure_threshold), 40);
        assert_eq!(offset_of!(GpuInspectorParams, flags), 44);
        assert_eq!(offset_of!(GpuInspectorParams, _reserved), 48);

        let pc = PushConstants::from_frame_with_inspector(
            FramePushConstants::default(),
            0xDEAD_BEEF_CAFE_0000,
        );
        assert_eq!(pc.scratch_bda5, 0xDEAD_BEEF_CAFE_0000);
        assert_eq!(size_of::<FramePushConstants>(), 72);
    }

    #[test]
    fn gpu_spatial_clip_params_layout_is_64_bytes_aligned_16() {
        assert_eq!(size_of::<GpuSpatialClipParams>(), 64);
        assert_eq!(align_of::<GpuSpatialClipParams>(), 16);
        assert_eq!(GpuSpatialClipParams::STRIDE, 64);
        assert_eq!(offset_of!(GpuSpatialClipParams, mode), 0);
        assert_eq!(offset_of!(GpuSpatialClipParams, flags), 4);
        assert_eq!(offset_of!(GpuSpatialClipParams, feather_px), 8);
        assert_eq!(offset_of!(GpuSpatialClipParams, _pad0), 12);
        assert_eq!(offset_of!(GpuSpatialClipParams, rect_origin), 16);
        assert_eq!(offset_of!(GpuSpatialClipParams, rect_size), 24);
        assert_eq!(offset_of!(GpuSpatialClipParams, origin_or_center), 32);
        assert_eq!(offset_of!(GpuSpatialClipParams, dir_or_bounds), 40);
        assert_eq!(offset_of!(GpuSpatialClipParams, band_range), 48);
        assert_eq!(offset_of!(GpuSpatialClipParams, _reserved), 56);

        let pc = PushConstants::from_frame(FramePushConstants::default())
            .with_spatial_clip_params(0xCAFE_BABE_1234_0000);
        assert_eq!(pc.scratch_bda3, 0xCAFE_BABE_1234_0000);

        let mut clip = GpuClipNode::from_aabb([0.0, 0.0, 100.0, 100.0]);
        assert!(!clip.has_spatial_clip());
        assert_eq!(clip.spatial_clip_idx(), None);
        clip.set_spatial_clip_idx(Some(7));
        assert!(clip.has_spatial_clip());
        assert_eq!(clip.spatial_clip_idx(), Some(7));
        assert!(!clip.is_corner_exempt());
        clip.set_corner_exempt(true);
        assert!(clip.has_spatial_clip());
        assert_eq!(clip.spatial_clip_idx(), Some(7));
        assert!(clip.is_corner_exempt());
        clip.set_spatial_clip_idx(None);
        assert!(!clip.has_spatial_clip());
        assert_eq!(clip.spatial_clip_idx(), None);
        assert!(clip.is_corner_exempt());
    }

    #[test]
    fn extended_inspector_and_subrect_tiling_are_orthogonal() {
        assert_eq!(IMAGE_FLAG_EXTENDED_INSPECTOR, 1 << 15);
        assert_eq!(IMAGE_FLAG_EXTENDED_INSPECTOR & IMAGE_FLAG_SUBRECT_TILE, 0);
        assert_eq!(
            IMAGE_FLAG_EXTENDED_INSPECTOR & IMAGE_FLAG_INSPECTOR_PARAMS,
            0
        );

        let tile_then_ext = GpuPayload::image_sampled(
            [0.1, 0.2],
            [0.6, 0.8],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bicubic,
            false,
        )
        .with_image_subrect_tiling([0.0, 0.0], [3.0, 3.0])
        .with_extended_inspector_idx(7);
        assert_eq!(
            tile_then_ext.image_subrect_tiling(),
            Some(([0.0, 0.0], [3.0, 3.0]))
        );
        assert!(tile_then_ext.image_has_extended_inspector());
        assert_eq!(tile_then_ext.image_extended_inspector_idx(), Some(7));
        assert!(!tile_then_ext.image_has_inspector_params());

        let ext_then_tile = GpuPayload::image_sampled(
            [0.1, 0.2],
            [0.6, 0.8],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Lanczos3,
            false,
        )
        .with_image_inspector_params(0.0, 1.0, 1.0, 1.0, 0.0)
        .with_extended_inspector_idx(42)
        .with_image_subrect_tiling([-1.0, -1.0], [2.0, 2.0]);
        assert_eq!(
            ext_then_tile.image_subrect_tiling(),
            Some(([-1.0, -1.0], [2.0, 2.0]))
        );
        assert!(ext_then_tile.image_has_extended_inspector());
        assert_eq!(ext_then_tile.image_extended_inspector_idx(), Some(42));
        assert!(!ext_then_tile.image_has_inspector_params());
    }

    #[test]
    fn gpu_compare_diff_params_is_64_bytes_aligned_16_with_locked_offsets() {
        assert_eq!(size_of::<GpuCompareDiffParams>(), 64);
        assert_eq!(align_of::<GpuCompareDiffParams>(), 16);
        assert_eq!(GpuCompareDiffParams::STRIDE, 64);
        assert_eq!(offset_of!(GpuCompareDiffParams, second_texture_slot), 0);
        assert_eq!(offset_of!(GpuCompareDiffParams, mode), 4);
        assert_eq!(offset_of!(GpuCompareDiffParams, diff_op), 8);
        assert_eq!(offset_of!(GpuCompareDiffParams, color_map), 12);
        assert_eq!(offset_of!(GpuCompareDiffParams, second_uv0), 16);
        assert_eq!(offset_of!(GpuCompareDiffParams, second_uv1), 24);
        assert_eq!(offset_of!(GpuCompareDiffParams, align_offset_uv), 32);
        assert_eq!(offset_of!(GpuCompareDiffParams, gain), 40);
        assert_eq!(offset_of!(GpuCompareDiffParams, split_or_alpha), 44);
        assert_eq!(offset_of!(GpuCompareDiffParams, threshold), 48);
        assert_eq!(offset_of!(GpuCompareDiffParams, checker_size), 52);
        assert_eq!(offset_of!(GpuCompareDiffParams, channel_mode), 56);
        assert_eq!(offset_of!(GpuCompareDiffParams, flags), 60);

        let pc = PushConstants::from_frame_with_inspector_and_compare(
            FramePushConstants::default(),
            0xDEAD_BEEF_CAFE_0000,
            0x1234_5678_9ABC_0000,
        );
        assert_eq!(pc.scratch_bda4, 0x1234_5678_9ABC_0000);
        assert_eq!(pc.scratch_bda5, 0xDEAD_BEEF_CAFE_0000);

        let pc_ex = PushConstants::from_frame_with_exploded_and_compare(
            FramePushConstants::default(),
            0xAAAA_BBBB_CCCC_0000,
            0xDEAD_BEEF_CAFE_0000,
            0x1234_5678_9ABC_0000,
        );
        assert_eq!(pc_ex.scratch_bda, 0xAAAA_BBBB_CCCC_0000);
        assert_eq!(pc_ex.scratch_bda4, 0x1234_5678_9ABC_0000);
        assert_eq!(pc_ex.scratch_bda5, 0xDEAD_BEEF_CAFE_0000);
    }

    #[test]
    fn compare_diff_flag_and_payload_slot_are_orthogonal_to_all_existing_image_flags() {
        assert_eq!(IMAGE_FLAG_COMPARE_DIFF, 1 << 16);
        let existing_mask = IMAGE_CHANNEL_MASK
            | IMAGE_FLAG_DISABLE_ALPHA
            | IMAGE_FILTER_MASK
            | IMAGE_FLAG_HALO_UV
            | IMAGE_FLAG_ROTATE_CCW90
            | IMAGE_ADDRESS_MODE_MASK
            | IMAGE_FLAG_LINEAR_INPUT
            | IMAGE_FLAG_INSPECTOR_PARAMS
            | IMAGE_FLAG_LINEAR_SOURCE
            | IMAGE_FLAG_SUBRECT_TILE
            | IMAGE_FLAG_EXTENDED_INSPECTOR;
        assert_eq!(IMAGE_FLAG_COMPARE_DIFF & existing_mask, 0);

        let combined = GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bilinear,
            false,
        )
        .with_image_inspector_params(-1.0, 2.0, 0.5, 2.2, 3.0)
        .with_extended_inspector_idx(11)
        .with_compare_diff_idx(29);
        assert!(combined.image_has_inspector_params());
        assert_eq!(combined._reserved[0], 3.0_f32.to_bits());
        assert_eq!(combined.image_extended_inspector_idx(), Some(11));
        assert!(combined.image_has_compare_diff());
        assert_eq!(combined.image_compare_diff_idx(), Some(29));

        let triple = GpuPayload::image_sampled(
            [0.1, 0.2],
            [0.8, 0.9],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bicubic,
            false,
        )
        .with_compare_diff_idx(5)
        .with_image_subrect_tiling([0.0, 0.0], [2.0, 2.0])
        .with_extended_inspector_idx(9);
        assert_eq!(
            triple.image_subrect_tiling(),
            Some(([0.0, 0.0], [2.0, 2.0]))
        );
        assert_eq!(triple.image_extended_inspector_idx(), Some(9));
        assert_eq!(triple.image_compare_diff_idx(), Some(5));
    }

    #[test]
    fn prim_flags_pack_sub_element_and_markers() {
        let f = PrimFlags::with_sub(SubElement::Border, PrimFlags::DARK_BG);
        assert_eq!(f.sub_element(), SubElement::Border as u8);
        assert!(f.contains(PrimFlags::DARK_BG));
        assert!(!f.contains(PrimFlags::MSDF));
    }

    #[test]
    fn gradient_flags_do_not_collide_with_text_markers() {
        for flag in [
            PrimFlags::GRADIENT_LINEAR,
            PrimFlags::GRADIENT_RADIAL,
            PrimFlags::INNER_SHADOW,
        ] {
            assert_eq!(flag.bits().count_ones(), 1);
            assert_eq!(flag.bits() & PrimFlags::SUB_ELEMENT_MASK.bits(), 0);
            assert_eq!(flag.bits() & PrimFlags::ELLIPSIS.bits(), 0);
            assert_eq!(flag.bits() & PrimFlags::SUBPIXEL.bits(), 0);
        }
        assert_eq!(
            PrimFlags::GRADIENT_ANY.bits(),
            PrimFlags::GRADIENT_LINEAR.bits() | PrimFlags::GRADIENT_RADIAL.bits()
        );
        assert!(PrimFlags::GRADIENT_ANY.contains(PrimFlags::GRADIENT_RADIAL));
    }

    #[test]
    fn gradient_payload_round_trips_its_stop_tokens() {
        let p = GpuPayload::gradient_linear([0.0, 0.0], [1.0, 1.0], 7, 42, 1.6);
        assert_eq!(p.gradient_tokens(), (7, 42));
        assert!((p.gradient_exponent() - 1.6).abs() < 1e-6);
        assert_eq!(p.p0, [0.0, 0.0]);
        assert_eq!(p.p1, [1.0, 1.0]);
        assert_eq!(size_of::<GpuPayload>(), 48);

        let r = GpuPayload::gradient_radial([0.5, 0.5], [0.5, 0.25], 3, 4, 1.0);
        assert_eq!(r.gradient_tokens(), (3, 4));
        assert_eq!(r.p1, [0.5, 0.25]);
    }

    #[test]
    fn blur_push_constants_are_32_bytes() {
        assert_eq!(size_of::<BlurPush>(), 32);
        assert_eq!(align_of::<BlurPush>(), 4);
        assert_eq!(BlurPush::SIZE, 32);
    }

    #[test]
    fn backdrop_composite_push_constants_are_80_bytes() {
        assert_eq!(size_of::<BackdropCompositePush>(), 80);
        assert_eq!(align_of::<BackdropCompositePush>(), 4);
        assert_eq!(BackdropCompositePush::SIZE, 80);
    }

    #[test]
    fn scatter_patch_matches_the_shader_layout() {
        assert_eq!(size_of::<GpuScatterPatch>(), 16);
        let p = GpuScatterPatch {
            dst_offset: 1,
            src_offset: 2,
            len: 64,
            _pad: 0,
        };
        assert_eq!(bytemuck::bytes_of(&p).len(), 16);
    }

    #[test]
    fn sorted_entry_is_16_bytes() {
        assert_eq!(size_of::<SortedEntry>(), 16);
    }

    #[test]
    fn bounds_include_shadow_bleed() {
        let mut p = GpuPrimitiveInstance {
            local_pos: [10.0, 20.0],
            size: [100.0, 50.0],
            ..Default::default()
        };
        p.set_shadow_blur(4.0);
        let (min, max) = p.bounds_with_shadow();
        assert_eq!(min, [-2.0, 8.0]);
        assert_eq!(max, [122.0, 82.0]);
    }

    #[test]
    fn image_channel_mask_and_alpha_flag_pack_into_payload() {
        assert_eq!(ImageChannelMask::default(), ImageChannelMask::Rgba);
        let p_rgba =
            GpuPayload::image_with_channel([0.1, 0.2], [0.9, 0.8], ImageChannelMask::Rgba, true);
        assert_eq!(p_rgba.p0, [0.1, 0.2]);
        assert_eq!(p_rgba.p1, [0.9, 0.8]);
        assert_eq!(p_rgba.flags, 0);

        let p_red_no_alpha =
            GpuPayload::image_with_channel([0.0, 0.0], [1.0, 1.0], ImageChannelMask::Red, false);
        assert_eq!(p_red_no_alpha.flags & 0x7, ImageChannelMask::Red as u32);
        assert_ne!(p_red_no_alpha.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);

        let p_luma =
            GpuPayload::image_with_channel([0.0, 0.0], [1.0, 1.0], ImageChannelMask::Luma, true);
        assert_eq!(p_luma.flags, 5);
        assert_eq!(p_luma.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);
        assert_eq!(p_luma.image_filter(), ExternalTextureFilter::Bilinear);
        assert!(!p_luma.image_has_halo_uv());
    }

    #[test]
    fn image_filter_seven_tiers_and_halo_flag_pack_into_payload() {
        assert_eq!(
            ExternalTextureFilter::default(),
            ExternalTextureFilter::Bilinear
        );
        assert_eq!(
            ExternalTextureFilter::Linear,
            ExternalTextureFilter::Bilinear
        );
        let all = [
            ExternalTextureFilter::Bilinear,
            ExternalTextureFilter::Nearest,
            ExternalTextureFilter::Trilinear,
            ExternalTextureFilter::Bicubic,
            ExternalTextureFilter::Mitchell,
            ExternalTextureFilter::Lanczos2,
            ExternalTextureFilter::Lanczos3,
        ];
        for (idx, filter) in all.iter().copied().enumerate() {
            assert_eq!(filter.as_u8() as usize, idx);
            assert_eq!(ExternalTextureFilter::from_u8(idx as u8), filter);
            let pl = GpuPayload::image_sampled(
                [4.0 / 520.0, 4.0 / 520.0],
                [516.0 / 520.0, 516.0 / 520.0],
                ImageChannelMask::Green,
                false,
                filter,
                true,
            );
            assert_eq!(pl.flags & 0x7, ImageChannelMask::Green as u32);
            assert_ne!(pl.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);
            assert_eq!(pl.image_filter(), filter);
            assert!(pl.image_has_halo_uv());
        }
        assert!(ExternalTextureFilter::Bicubic.is_shader_reconstructed());
        assert!(ExternalTextureFilter::Mitchell.is_shader_reconstructed());
        assert!(ExternalTextureFilter::Lanczos2.is_shader_reconstructed());
        assert!(ExternalTextureFilter::Lanczos3.is_shader_reconstructed());
        assert!(!ExternalTextureFilter::Bilinear.is_shader_reconstructed());
        assert!(!ExternalTextureFilter::Nearest.is_shader_reconstructed());
        assert!(!ExternalTextureFilter::Trilinear.is_shader_reconstructed());
    }

    #[test]
    fn image_address_mode_packs_into_payload_bits_9_to_10_without_crosstalk() {
        use crate::pipeline::TextureAddressMode;

        assert_eq!(IMAGE_ADDRESS_MODE_SHIFT, 9);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK, 0x3 << 9);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK & IMAGE_FILTER_MASK, 0);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK & IMAGE_FLAG_HALO_UV, 0);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK & IMAGE_FLAG_ROTATE_CCW90, 0);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK & IMAGE_FLAG_LINEAR_INPUT, 0);
        assert_eq!(IMAGE_FLAG_LINEAR_INPUT & IMAGE_FLAG_INSPECTOR_PARAMS, 0);
        assert_eq!(IMAGE_FLAG_INSPECTOR_PARAMS & IMAGE_FLAG_SUBRECT_TILE, 0);
        assert_eq!(IMAGE_FLAG_LINEAR_SOURCE & IMAGE_FLAG_SUBRECT_TILE, 0);
        let base = GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Linear,
            false,
        );
        assert!(!base.image_linear_source());
        let with_linear = base.with_image_linear_source(true);
        assert!(with_linear.image_linear_source());
        assert_ne!(with_linear.flags & IMAGE_FLAG_LINEAR_SOURCE, 0);
        assert!(
            !with_linear
                .with_image_linear_source(false)
                .image_linear_source()
        );

        let subrect_pl = GpuPayload::image_sampled(
            [0.25, 0.25],
            [0.5, 0.5],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bilinear,
            false,
        )
        .with_image_address_mode(crate::pipeline::TextureAddressMode::MirroredRepeat)
        .with_image_rotate_ccw90(true)
        .with_image_subrect_tiling([-1.0, -2.0], [3.0, 4.0]);
        assert_eq!(
            subrect_pl.image_subrect_tiling(),
            Some(([-1.0, -2.0], [3.0, 4.0]))
        );
        assert!(!subrect_pl.image_has_inspector_params());

        let inspector_pl =
            GpuPayload::image_with_channel([0.0, 0.0], [1.0, 1.0], ImageChannelMask::Rgba, true)
                .with_image_linear_input(true)
                .with_image_inspector_params(-0.5, 2.5, 1.25, 2.2, 3.0);
        assert_eq!(size_of::<GpuPayload>(), 48);
        assert!(inspector_pl.image_linear_input());
        assert!(inspector_pl.image_has_inspector_params());
        assert_eq!(inspector_pl.image_inspector_range(), (-0.5, 2.5));
        assert_eq!(inspector_pl.image_inspector_exposure(), 1.25);
        assert_eq!(inspector_pl.image_inspector_gamma(), 2.2);
        assert_eq!(inspector_pl.image_inspector_mip_level(), 3.0);

        let base = GpuPayload::image_sampled(
            [0.0, 0.0],
            [2.0, 2.0],
            ImageChannelMask::Blue,
            false,
            ExternalTextureFilter::Lanczos3,
            true,
        )
        .with_image_rotate_ccw90(true);
        assert_eq!(base.image_address_mode(), TextureAddressMode::ClampToEdge);

        for (mode, expected_bits) in [
            (TextureAddressMode::ClampToEdge, 0u32),
            (TextureAddressMode::Repeat, 1u32),
            (TextureAddressMode::MirroredRepeat, 2u32),
        ] {
            let pl = base.with_image_address_mode(mode);
            assert_eq!(
                (pl.flags & IMAGE_ADDRESS_MODE_MASK) >> IMAGE_ADDRESS_MODE_SHIFT,
                expected_bits
            );
            assert_eq!(pl.image_address_mode(), mode);
            assert_eq!(pl.flags & 0x7, ImageChannelMask::Blue as u32);
            assert_ne!(pl.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);
            assert_eq!(pl.image_filter(), ExternalTextureFilter::Lanczos3);
            assert!(pl.image_has_halo_uv());
            assert!(pl.image_rotate_ccw90());
        }

        let overwritten = base
            .with_image_address_mode(TextureAddressMode::MirroredRepeat)
            .with_image_address_mode(TextureAddressMode::Repeat);
        assert_eq!(overwritten.image_address_mode(), TextureAddressMode::Repeat);
    }

    #[test]
    fn procedural_grid_prim_type_and_payload_pack_cleanly() {
        assert_eq!(PrimType::ProceduralGrid as u8, 8);
        assert_eq!(PrimType::from_u8(8), PrimType::ProceduralGrid);
        assert!(!PrimType::ProceduralGrid.is_text());

        let w = GpuPrimitiveInstance::pack_type(PrimType::ProceduralGrid, BlendMode::Normal, 1);
        assert_eq!(
            GpuPrimitiveInstance::unpack_type(w),
            (PrimType::ProceduralGrid, BlendMode::Normal, 1)
        );

        let minor = [0x11, 0x22, 0x33, 0x44];
        let major = [0xAA, 0xBB, 0xCC, 0xDD];
        assert_eq!(pack_rgba8(minor), 0x4433_2211);
        assert_eq!(pack_rgba8(major), 0xDDCC_BBAA);

        let pl = GpuPayload::procedural_grid([4.0, -8.0], 16.0, 64.0, 1.0, 2.0, minor, major);
        assert_eq!(pl.p0, [4.0, -8.0]);
        assert_eq!(pl.p1, [16.0, 64.0]);
        assert_eq!(pl.p2, [1.0, 2.0]);
        assert_eq!(pl.extra, 0x4433_2211);
        assert_eq!(pl.flags, 0xDDCC_BBAA);
        assert_eq!(size_of::<GpuPayload>(), 48);
    }

    #[test]
    fn direct_rgba_flags_gradient_rgba_checkerboard_and_triangle_payloads_pack_cleanly() {
        assert_eq!(PrimType::Triangle as u8, 9);
        assert_eq!(PrimType::from_u8(9), PrimType::Triangle);
        assert!(!PrimType::Triangle.is_text());
        assert_eq!(PrimType::ConcaveCorner as u8, 11);
        assert_eq!(PrimType::from_u8(11), PrimType::ConcaveCorner);
        assert!(!PrimType::ConcaveCorner.is_text());

        let new_flags = [
            PrimFlags::DIRECT_RGBA_FILL,
            PrimFlags::DIRECT_RGBA_BORDER,
            PrimFlags::CHECKERBOARD,
        ];
        for flag in new_flags {
            assert_eq!(flag.bits() & PrimFlags::SUB_ELEMENT_MASK.bits(), 0);
            assert_eq!(flag.bits() & PrimFlags::GRADIENT_ANY.bits(), 0);
            assert_eq!(flag.bits() & PrimFlags::NO_AA.bits(), 0);
        }
        assert_eq!(
            PrimFlags::DIRECT_RGBA_FILL.bits() & PrimFlags::DIRECT_RGBA_BORDER.bits(),
            0
        );
        assert_eq!(
            PrimFlags::DIRECT_RGBA_FILL.bits() & PrimFlags::CHECKERBOARD.bits(),
            0
        );

        let start = [20, 40, 60, 255];
        let end = [200, 180, 160, 128];
        let g = GpuPayload::gradient_linear_rgba([0.0, 0.5], [1.0, 0.5], start, end, 1.0);
        assert!(g.is_direct_rgba_gradient());
        assert_eq!(g.gradient_rgba_stops(), Some((start, end)));
        assert_eq!(g.gradient_exponent(), 1.0);

        let token_g = GpuPayload::gradient_linear([0.0, 0.0], [1.0, 1.0], 2, 5, 1.0);
        assert!(!token_g.is_direct_rgba_gradient());
        assert!(!token_g.is_mirrored_gradient());
        assert_eq!(token_g.gradient_rgba_stops(), None);

        assert_eq!(GRADIENT_MIRRORED, GRADIENT_FLAG_MIRRORED);
        assert_eq!(GRADIENT_FLAG_DIRECT_RGBA & GRADIENT_FLAG_MIRRORED, 0);
        let mirrored_token =
            GpuPayload::gradient_linear_mirrored([-0.4, 0.0], [0.4, 0.15], 11, 22, 1.0);
        assert!(mirrored_token.is_mirrored_gradient());
        assert!(!mirrored_token.is_direct_rgba_gradient());
        assert_eq!(mirrored_token.gradient_tokens(), (11, 22));
        assert_eq!(mirrored_token.gradient_exponent(), 1.0);

        let mirrored_rgba =
            GpuPayload::gradient_linear_rgba_mirrored([0.0, 0.5], [1.0, 0.5], start, end, 1.2);
        assert!(mirrored_rgba.is_mirrored_gradient());
        assert!(mirrored_rgba.is_direct_rgba_gradient());
        assert_eq!(mirrored_rgba.gradient_rgba_stops(), Some((start, end)));
        assert_eq!(mirrored_rgba.gradient_exponent(), 1.2);

        let cb =
            GpuPayload::checkerboard([2.0, 3.0], 12.0, [220, 220, 220, 255], [180, 180, 180, 255]);
        assert_eq!(cb.p0, [2.0, 3.0]);
        assert_eq!(cb.p1[0], 12.0);
        assert_eq!(unpack_rgba8(cb.extra), [220, 220, 220, 255]);
        assert_eq!(unpack_rgba8(cb.flags), [180, 180, 180, 255]);

        let tri = GpuPayload::triangle(
            [0.0, 0.0],
            [10.0, 0.0],
            [5.0, 10.0],
            TRIANGLE_EDGE_AA_0 | TRIANGLE_EDGE_AA_2,
        );
        assert_eq!(tri.p0, [0.0, 0.0]);
        assert_eq!(tri.p1, [10.0, 0.0]);
        assert_eq!(tri.p2, [5.0, 10.0]);
        assert_eq!(tri.flags, TRIANGLE_EDGE_AA_0 | TRIANGLE_EDGE_AA_2);
        assert_eq!(size_of::<GpuPrimitiveInstance>(), 64);
        assert_eq!(size_of::<GpuPayload>(), 48);
    }

    #[test]
    fn is_filled_with_distinguishes_solid_token_fills_from_strokes_and_invisible_prims() {
        use unbound_theme::Token;

        let make_prim =
            |kind: PrimType, fill: Token, border: Token, flags: PrimFlags, opacity: f32| {
                GpuPrimitiveInstance {
                    size: [120.0, 32.0],
                    fill_token_or_uv: u32::from(fill.raw()),
                    border_token_or_tex: u32::from(border.raw()),
                    prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                        kind,
                        BlendMode::Normal,
                        flags.bits(),
                    ),
                    z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, opacity),
                    ..GpuPrimitiveInstance::default()
                }
            };

        let solid = make_prim(
            PrimType::RoundedRect,
            Token::ACCENT,
            Token::NONE,
            PrimFlags::EMPTY,
            1.0,
        );
        assert!(solid.is_filled_with(Token::ACCENT));
        assert!(!solid.is_filled_with(Token::SURFACE));
        assert!(!solid.is_filled_with(Token::NONE));

        for solid_kind in [
            PrimType::Curve,
            PrimType::Line,
            PrimType::Triangle,
            PrimType::Arc,
            PrimType::ConcaveCorner,
        ] {
            let p = make_prim(
                solid_kind,
                Token::ACCENT,
                Token::NONE,
                PrimFlags::EMPTY,
                1.0,
            );
            assert!(p.is_filled_with(Token::ACCENT));
        }

        let focus_ring = make_prim(
            PrimType::Stroke,
            Token::NONE,
            Token::ACCENT,
            PrimFlags::EMPTY,
            1.0,
        );
        assert!(!focus_ring.is_filled_with(Token::ACCENT));
        assert!(!focus_ring.is_filled_with(Token::NONE));

        let stroke_with_fill = make_prim(
            PrimType::Stroke,
            Token::ACCENT,
            Token::ACCENT,
            PrimFlags::EMPTY,
            1.0,
        );
        assert!(!stroke_with_fill.is_filled_with(Token::ACCENT));

        let hidden = make_prim(
            PrimType::RoundedRect,
            Token::ACCENT,
            Token::NONE,
            PrimFlags::EMPTY,
            0.0,
        );
        assert!(!hidden.is_filled_with(Token::ACCENT));

        for non_solid in [
            PrimType::Shadow,
            PrimType::Image,
            PrimType::Glyph,
            PrimType::GlyphColor,
            PrimType::ProceduralGrid,
        ] {
            let p = make_prim(non_solid, Token::ACCENT, Token::NONE, PrimFlags::EMPTY, 1.0);
            assert!(!p.is_filled_with(Token::ACCENT));
        }

        for flag in [
            PrimFlags::DIRECT_RGBA_FILL,
            PrimFlags::GRADIENT_LINEAR,
            PrimFlags::GRADIENT_RADIAL,
            PrimFlags::CHECKERBOARD,
        ] {
            let p = make_prim(PrimType::RoundedRect, Token::ACCENT, Token::NONE, flag, 1.0);
            assert!(!p.is_filled_with(Token::ACCENT));
        }
    }

    #[test]
    fn gpu_clip_node_corner_exempt_flag_round_trips_and_preserves_80b_layout() {
        assert_eq!(core::mem::size_of::<GpuClipNode>(), 80);
        assert_eq!(core::mem::align_of::<GpuClipNode>(), 16);

        let mut clip = GpuClipNode::from_aabb([0.0, 0.0, 100.0, 100.0]);
        assert!(!clip.is_corner_exempt());

        clip.set_corner_exempt(true);
        assert!(clip.is_corner_exempt());
        assert_eq!(
            clip._pad[0] & CLIP_FLAG_CORNER_EXEMPT,
            CLIP_FLAG_CORNER_EXEMPT
        );

        clip.set_corner_exempt(false);
        assert!(!clip.is_corner_exempt());

        let exempt = GpuClipNode::from_aabb([0.0, 0.0, 50.0, 50.0]).with_corner_exempt();
        assert!(exempt.is_corner_exempt());
    }

    #[test]
    fn gpu_clip_node_default_uses_noop_rounded_clip_sentinel() {
        let clip = GpuClipNode::default();
        assert_eq!(clip.aabb_clip, [0.0; 4]);
        assert_eq!(clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
        assert_eq!(clip.rounded_clip_1, NOOP_ROUNDED_CLIP);
        assert_eq!(clip.radii_0, [0; 4]);
        assert_eq!(clip.radii_1, [0; 4]);
        assert!(!is_finite_rounded_clip(NOOP_ROUNDED_CLIP));
        assert!(!is_finite_rounded_clip(clip.rounded_clip_0));
        assert!(!is_finite_rounded_clip(clip.rounded_clip_1));
        assert!(is_finite_rounded_clip([16.0, 32.0, 100.0, 40.0]));
        assert!(!is_finite_rounded_clip([0.0, 0.0, 1.0e8, 40.0]));
        assert!(!is_finite_rounded_clip([0.0, 0.0, 40.0, 1.0e8]));
    }

    #[test]
    fn gradient_premultiplied_interpolation_is_monotonic_across_disjoint_alphas() {
        let c0 = [0.0103_f32, 0.0103, 0.0103, 1.0];
        let c1 = [1.0_f32, 1.0, 1.0, 6.0 / 255.0];
        let bg = 0.0097_f32;

        let composite_luma = |g: [f32; 4]| g[0] * g[3] + bg * (1.0 - g[3]);
        let start_luma = composite_luma(interpolate_gradient_premultiplied(c0, c1, 0.0));
        let end_luma = composite_luma(interpolate_gradient_premultiplied(c0, c1, 1.0));
        assert!(end_luma > start_luma);

        let mut prev = start_luma;
        for step in 0..=100 {
            let t = step as f32 / 100.0;
            let g = interpolate_gradient_premultiplied(c0, c1, t);
            assert!(g.iter().all(|v| v.is_finite()));
            let luma = composite_luma(g);
            assert!(
                luma + 1e-6 >= prev,
                "composited luma must be monotonic at t={t}: prev={prev}, luma={luma}"
            );
            assert!(
                luma <= end_luma + 1e-6,
                "composited luma must not overshoot endpoint at t={t}: luma={luma}, end={end_luma}"
            );
            prev = luma;
        }

        let feather_mid =
            interpolate_gradient_premultiplied([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0], 0.5);
        assert!((feather_mid[0] - 1.0).abs() < 1e-6);
        assert!((feather_mid[1] - 1.0).abs() < 1e-6);
        assert!((feather_mid[2] - 1.0).abs() < 1e-6);
        assert!((feather_mid[3] - 0.5).abs() < 1e-6);

        let opaque_a = [0.2_f32, 0.4, 0.6, 1.0];
        let opaque_b = [0.8_f32, 0.5, 0.1, 1.0];
        for t in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
            let got = interpolate_gradient_premultiplied(opaque_a, opaque_b, t);
            for ch in 0..4 {
                let expected = opaque_a[ch] * (1.0 - t) + opaque_b[ch] * t;
                assert!((got[ch] - expected).abs() < 1e-6);
            }
        }

        let zero =
            interpolate_gradient_premultiplied([1.0, 0.5, 0.2, 0.0], [0.3, 0.7, 0.9, 0.0], 0.5);
        assert_eq!(zero, [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            interpolate_gradient_premultiplied(opaque_a, opaque_b, -0.5),
            opaque_a
        );
        assert_eq!(
            interpolate_gradient_premultiplied(opaque_a, opaque_b, 1.5),
            opaque_b
        );
        assert_eq!(
            interpolate_gradient_premultiplied(opaque_a, opaque_b, f32::NAN),
            opaque_a
        );
        assert_eq!(
            interpolate_gradient_premultiplied(opaque_a, opaque_b, f32::INFINITY),
            opaque_a
        );
        assert_eq!(
            GpuPrimitiveInstance::pack_z_opacity(12, f32::NAN) & 0xFFFF,
            0
        );
        assert_eq!(
            GpuPrimitiveInstance::pack_z_opacity(12, f32::INFINITY) & 0xFFFF,
            0
        );
    }

    #[test]
    fn common_slang_gradient_color_uses_premultiplied_alpha_interpolation() {
        let src = include_str!("../shaders/common.slang");
        let (_, body) = src
            .split_once(
                "public float4 gradient_color_for(PC pc, Payload pl, float t, bool use_opaque)",
            )
            .expect("gradient_color_for must exist in common.slang");
        let (fn_src, _) = body
            .split_once("\n}\n")
            .expect("gradient_color_for closing brace");

        assert!(fn_src.contains("c0.rgb * c0.a"));
        assert!(fn_src.contains("c1.rgb * c1.a"));
        assert!(fn_src.contains("pm.rgb / pm.a"));
        assert!(
            !fn_src.contains("return lerp(c0, c1,") && !fn_src.contains("return mix(c0, c1,"),
            "gradient_color must not use straight RGBA lerp/mix"
        );
    }
}
