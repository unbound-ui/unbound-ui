use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::primitive::instance;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum GridPatternMode {
    #[default]
    Lines = 0,
    Dots = 1,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProceduralGridDesc {
    pub rect: Rect,
    pub origin_offset: Vec2,
    pub minor_spacing: f32,
    pub major_spacing: f32,
    pub minor_line_width: f32,
    pub major_line_width: f32,
    pub minor_rgba: [u8; 4],
    pub major_rgba: [u8; 4],
    pub radius: [f32; 4],
    pub rotation_rad: f32,
    pub mode: GridPatternMode,
    pub opacity: f32,
    pub z: u16,
}

impl Default for ProceduralGridDesc {
    fn default() -> Self {
        Self::new(Rect::ZERO)
    }
}

impl ProceduralGridDesc {
    #[must_use]
    pub const fn new(rect: Rect) -> Self {
        Self {
            rect,
            origin_offset: Vec2::ZERO,
            minor_spacing: 16.0,
            major_spacing: 64.0,
            minor_line_width: 1.0,
            major_line_width: 1.0,
            minor_rgba: [128, 128, 128, 48],
            major_rgba: [128, 128, 128, 112],
            radius: [0.0; 4],
            rotation_rad: 0.0,
            mode: GridPatternMode::Lines,
            opacity: 1.0,
            z: 100,
        }
    }

    #[must_use]
    pub const fn with_origin_offset(mut self, offset: Vec2) -> Self {
        self.origin_offset = offset;
        self
    }

    #[must_use]
    pub const fn origin_offset(self, offset: Vec2) -> Self {
        self.with_origin_offset(offset)
    }

    #[must_use]
    pub const fn with_minor_spacing(mut self, spacing: f32) -> Self {
        self.minor_spacing = spacing;
        self
    }

    #[must_use]
    pub const fn minor_spacing(self, spacing: f32) -> Self {
        self.with_minor_spacing(spacing)
    }

    #[must_use]
    pub const fn with_major_spacing(mut self, spacing: f32) -> Self {
        self.major_spacing = spacing;
        self
    }

    #[must_use]
    pub const fn major_spacing(self, spacing: f32) -> Self {
        self.with_major_spacing(spacing)
    }

    #[must_use]
    pub const fn with_minor_line_width(mut self, width: f32) -> Self {
        self.minor_line_width = width;
        self
    }

    #[must_use]
    pub const fn minor_line_width(self, width: f32) -> Self {
        self.with_minor_line_width(width)
    }

    #[must_use]
    pub const fn with_major_line_width(mut self, width: f32) -> Self {
        self.major_line_width = width;
        self
    }

    #[must_use]
    pub const fn major_line_width(self, width: f32) -> Self {
        self.with_major_line_width(width)
    }

    #[must_use]
    pub const fn with_minor_rgba(mut self, rgba: [u8; 4]) -> Self {
        self.minor_rgba = rgba;
        self
    }

    #[must_use]
    pub const fn minor_rgba(self, rgba: [u8; 4]) -> Self {
        self.with_minor_rgba(rgba)
    }

    #[must_use]
    pub const fn with_major_rgba(mut self, rgba: [u8; 4]) -> Self {
        self.major_rgba = rgba;
        self
    }

    #[must_use]
    pub const fn major_rgba(self, rgba: [u8; 4]) -> Self {
        self.with_major_rgba(rgba)
    }

    #[must_use]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = [radius; 4];
        self
    }

    #[must_use]
    pub const fn with_radii(mut self, radii: [f32; 4]) -> Self {
        self.radius = radii;
        self
    }

    #[must_use]
    pub const fn with_rotation_rad(mut self, rotation_rad: f32) -> Self {
        self.rotation_rad = rotation_rad;
        self
    }

    #[must_use]
    pub fn with_rotation_deg(mut self, rotation_deg: f32) -> Self {
        self.rotation_rad = rotation_deg.to_radians();
        self
    }

    #[must_use]
    pub const fn with_mode(mut self, mode: GridPatternMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub const fn with_dots(mut self, dots: bool) -> Self {
        self.mode = if dots {
            GridPatternMode::Dots
        } else {
            GridPatternMode::Lines
        };
        self
    }

    #[must_use]
    pub fn with_zoom(mut self, zoom: f32) -> Self {
        let z = zoom.max(1e-4);
        if self.minor_spacing > 0.0 {
            self.minor_spacing *= z;
        }
        if self.major_spacing > 0.0 {
            self.major_spacing *= z;
        }
        self
    }

    #[must_use]
    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    #[must_use]
    pub const fn opacity(self, opacity: f32) -> Self {
        self.with_opacity(opacity)
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn z(self, z: u16) -> Self {
        self.with_z(z)
    }
}

#[must_use]
pub fn emit_procedural_grid(desc: &ProceduralGridDesc) -> WidgetOutput {
    let mut prim = instance(
        desc.rect,
        desc.radius,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::ProceduralGrid,
        SubElement::Background,
        desc.z,
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, desc.opacity.clamp(0.0, 1.0));
    prim.extra_payload_idx = 0;

    let payload = GpuPayload::procedural_grid_ex(
        [desc.origin_offset.x, desc.origin_offset.y],
        desc.minor_spacing,
        desc.major_spacing,
        desc.minor_line_width,
        desc.major_line_width,
        desc.minor_rgba,
        desc.major_rgba,
        desc.rotation_rad,
        desc.mode as u32,
    );

    WidgetOutput {
        primitives: vec![prim],
        payloads: vec![payload],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::pack_rgba8;

    #[test]
    fn emit_procedural_grid_produces_one_primitive_and_one_payload() {
        let desc = ProceduralGridDesc::new(Rect::new(10.0, 20.0, 400.0, 300.0))
            .with_origin_offset(Vec2::new(6.0, -4.0))
            .with_minor_spacing(20.0)
            .with_major_spacing(100.0)
            .with_minor_line_width(1.0)
            .with_major_line_width(2.0)
            .with_minor_rgba([10, 20, 30, 40])
            .with_major_rgba([50, 60, 70, 200])
            .with_opacity(0.75)
            .with_z(250);

        let out = emit_procedural_grid(&desc);
        assert_eq!(out.primitives.len(), 1);
        assert_eq!(out.payloads.len(), 1);

        let prim = &out.primitives[0];
        assert_eq!(prim.prim_type(), PrimType::ProceduralGrid);
        assert_eq!(prim.local_pos, [10.0, 20.0]);
        assert_eq!(prim.size, [400.0, 300.0]);
        assert_eq!(prim.depth_u16(), 250);
        assert!((prim.opacity() - 0.75).abs() < 1e-3);
        assert_eq!(prim.extra_payload_idx, 0);
        assert!(WidgetOutput::primitive_uses_payload(prim));

        let pl = &out.payloads[0];
        assert_eq!(pl.p0, [6.0, -4.0]);
        assert_eq!(pl.p1, [20.0, 100.0]);
        assert_eq!(pl.p2, [1.0, 2.0]);
        assert_eq!(pl.extra, pack_rgba8([10, 20, 30, 40]));
        assert_eq!(pl.flags, pack_rgba8([50, 60, 70, 200]));
        assert_eq!(pl.line_width, 0.0);
        assert_eq!(pl._reserved[0], 0);
    }

    #[test]
    fn emit_procedural_grid_supports_rotation_dots_and_zoom() {
        let desc = ProceduralGridDesc::new(Rect::new(0.0, 0.0, 800.0, 600.0))
            .with_rotation_deg(30.0)
            .with_dots(true)
            .with_zoom(2.0);
        let out = emit_procedural_grid(&desc);
        let pl = &out.payloads[0];
        assert!((pl.line_width - 30.0_f32.to_radians()).abs() < 1e-5);
        assert_eq!(pl._reserved[0], GridPatternMode::Dots as u32);
        assert_eq!(pl.p1, [32.0, 128.0]);
    }
}
