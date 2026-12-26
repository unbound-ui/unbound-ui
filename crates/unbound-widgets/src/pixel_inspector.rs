
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs_with_opacity, instance, outlined};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 6.0;
const SWATCH_RADIUS: f32 = 3.0;
const PANEL_PADDING: f32 = 6.0;
const SWATCH_SIZE: f32 = 16.0;
const READOUT_FONT_SIZE: f32 = 11.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelSample {
    pub x: i32,
    pub y: i32,
    pub rgba: [u8; 4],
}

impl PixelSample {
    #[must_use]
    pub const fn new(x: i32, y: i32, rgba: [u8; 4]) -> Self {
        Self { x, y, rgba }
    }

    #[must_use]
    pub fn hex_rgb(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}",
            self.rgba[0], self.rgba[1], self.rgba[2]
        )
    }

    #[must_use]
    pub fn hex_rgba(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            self.rgba[0], self.rgba[1], self.rgba[2], self.rgba[3]
        )
    }

    #[must_use]
    pub fn coord_label(&self) -> String {
        format!("{}, {}", self.x, self.y)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PixelInspectorDesc {
    pub rect: Rect,
    pub sample: Option<PixelSample>,
    pub zoom: f32,
    pub visible: bool,
    pub label: String,
    pub z: u16,
}

impl PixelInspectorDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            sample: None,
            zoom: 1.0,
            visible: true,
            label: "Pixel Inspector".to_owned(),
            z: 920,
        }
    }

    #[must_use]
    pub const fn with_sample(mut self, sample: Option<PixelSample>) -> Self {
        self.sample = sample;
        self
    }

    #[must_use]
    pub const fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = zoom;
        self
    }

    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn swatch_rect(&self) -> Rect {
        let size = SWATCH_SIZE.min((self.rect.height() - PANEL_PADDING * 2.0).max(4.0));
        let y = self.rect.origin.y + (self.rect.height() - size) * 0.5;
        Rect::new(self.rect.origin.x + PANEL_PADDING, y, size, size)
    }

    #[must_use]
    pub fn formatted_readout(&self) -> String {
        match self.sample {
            Some(s) => format!("{}  {}  A:{}", s.coord_label(), s.hex_rgb(), s.rgba[3]),
            None => String::new(),
        }
    }
}

#[must_use]
pub fn emit_pixel_inspector(
    node: u64,
    desc: &PixelInspectorDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_pixel_inspector_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_pixel_inspector_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &PixelInspectorDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let is_shown = desc.visible && desc.sample.is_some() && !state.disabled;
    let opacity = if is_shown { 1.0 } else { 0.0 };
    let z = desc.z;

    let border_token = if state.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        match state.phase {
            PointerPhase::Hovered => Token::OUTLINE_STRONG,
            PointerPhase::Pressed => Token::ACCENT,
            PointerPhase::Idle => Token::OUTLINE,
        }
    };
    let mut surfaces = smallvec::SmallVec::new();
    surfaces.push(
        SurfaceChrome::overlay(desc.rect, z)
            .with_node(node)
            .with_radius(PANEL_RADIUS)
            .with_elevation(OverlayElevationTier::Tooltip)
            .with_border_token(border_token)
            .with_opacity(opacity),
    );

    let swatch_rect = desc.swatch_rect();
    let sample_rgba = desc.sample.map_or([0, 0, 0, 0], |s| s.rgba);
    let mut swatch = instance(
        swatch_rect,
        [SWATCH_RADIUS; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        z + 1,
    );
    swatch.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Content, PrimFlags::DIRECT_RGBA_FILL).bits(),
    );
    swatch.fill_token_or_uv = pack_rgba8(sample_rgba);
    swatch.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);

    let mut swatch_border = outlined(
        swatch_rect,
        SWATCH_RADIUS,
        Token::NONE,
        Token::OUTLINE,
        1.0,
        0.0,
        z + 1,
    );
    swatch_border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);

    let mut primitives = vec![swatch, swatch_border];
    let mut payloads: Vec<GpuPayload> = Vec::new();

    if is_shown {
        let readout = desc.formatted_readout();
        let text_origin = Vec2::new(
            swatch_rect.origin.x + swatch_rect.width() + PANEL_PADDING,
            desc.rect.origin.y + (desc.rect.height() - READOUT_FONT_SIZE) * 0.5,
        );
        let quads = shape(&readout, text_origin, READOUT_FONT_SIZE);
        glyphs_with_opacity(
            &quads,
            Token::TEXT_PRIMARY,
            opacity,
            z + 1,
            &mut primitives,
            &mut payloads,
        );
    }

    let mut a11y = A11yNode::new(Role::Group, desc.label.clone(), desc.rect);
    if !desc.formatted_readout().is_empty() {
        a11y.description = desc.formatted_readout();
    }

    WidgetOutput {
        primitives,
        payloads,
        a11y: Some(a11y),
        focusable: false,
        surfaces,
        ..WidgetOutput::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_sample_formats_coordinates_and_hex() {
        let sample = PixelSample::new(128, 256, [0x1A, 0x7F, 0xFF, 0xC8]);
        assert_eq!(sample.coord_label(), "128, 256");
        assert_eq!(sample.hex_rgb(), "#1A7FFF");
        assert_eq!(sample.hex_rgba(), "#1A7FFFC8");

        let desc = PixelInspectorDesc::new(Rect::new(10.0, 10.0, 180.0, 28.0))
            .with_sample(Some(sample))
            .with_zoom(12.0);
        assert_eq!(desc.formatted_readout(), "128, 256  #1A7FFF  A:200");
    }

    #[test]
    fn inspector_keeps_constant_primitive_count_without_shaper() {
        let sample = PixelSample::new(10, 20, [255, 0, 128, 255]);
        let visible_desc =
            PixelInspectorDesc::new(Rect::new(0.0, 0.0, 180.0, 28.0)).with_sample(Some(sample));
        let hidden_desc =
            PixelInspectorDesc::new(Rect::new(0.0, 0.0, 180.0, 28.0)).with_visible(false);

        let out_visible = emit_pixel_inspector(1, &visible_desc, ControlState::default());
        let out_hidden = emit_pixel_inspector(
            1,
            &hidden_desc,
            ControlState {
                phase: PointerPhase::Hovered,
                focused: true,
                focus_visible: true,
                disabled: false,
                selected: false,
            },
        );
        assert_eq!(out_visible.primitives.len(), 2);
        assert_eq!(out_hidden.primitives.len(), 2);
        assert_eq!(out_visible.surfaces.len(), 1);
        assert_eq!(out_hidden.surfaces.len(), 1);
        assert!(
            out_visible
                .primitives
                .iter()
                .all(|p| p.prim_type() != PrimType::Shadow)
        );
    }
}
