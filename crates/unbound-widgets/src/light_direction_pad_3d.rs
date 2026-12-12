//! Standalone 3D virtual hemisphere light pad (`LightDirectionPad3D`) and companion
//! lightweight surface material parameter controls.
//!
//! Provides:
//! - Total, NaN-free 2D-to-hemisphere light vector projection
//!   ([`hemisphere_point_to_light_dir`] and [`light_dir_to_hemisphere_point`]);
//! - Analytic GPU primitive rendering (`arc_stroke`, `polyline_stroke`, `outlined`) with
//!   zero dot-stamping;
//! - Companion surface material controls for GGX `roughness`, `metallic`, wireframe
//!   opacity & preset color swatches, and single-slot surface texture mode
//!   (`None`, `Albedo`, `MatCap`).

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_gpu::{MeshSurfaceTextureSlot, MeshViewportParams};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::Token;

use crate::primitive::{
    arc_stroke, glyphs_with_opacity, instance, outlined, polyline_stroke, surface, surface_colored,
};
use crate::switch::CONTROL_LAYER;
use crate::viewport_3d::{VIEWPORT_3D_DEFAULT_Z, Viewport3DEvent};
use crate::{ControlState, WidgetOutput};

/// Default logical width of the light direction pad panel (matches 280px side docks).
pub const LIGHT_PAD_3D_DEFAULT_WIDTH: f32 = 280.0;

/// Default logical diameter of the circular virtual hemisphere pad.
pub const LIGHT_PAD_3D_DEFAULT_PAD_SIZE: f32 = 136.0;

/// Default draw-order key for the light direction pad panel.
pub const LIGHT_PAD_3D_DEFAULT_Z: u16 = VIEWPORT_3D_DEFAULT_Z + 12;

/// Minimum vertical Z component on the upper hemisphere so the key light never degenerates.
pub const LIGHT_PAD_MIN_Z_COMPONENT: f32 = 0.05;

/// Minimum GGX surface roughness value.
pub const LIGHT_PAD_MIN_ROUGHNESS: f32 = 0.04;

/// Maximum GGX surface roughness value.
pub const LIGHT_PAD_MAX_ROUGHNESS: f32 = 1.0;

/// Preset wireframe RGBA colors offered by the companion swatch strip.
pub const WIREFRAME_COLOR_SWATCHES: [[f32; 4]; 6] = [
    [0.10, 0.85, 0.95, 1.0], // Cyan (default MeshViewportParams wireframe color)
    [1.00, 0.72, 0.18, 1.0], // Amber
    [0.95, 0.96, 0.98, 1.0], // Light neutral
    [0.35, 0.92, 0.45, 1.0], // Emerald
    [0.98, 0.36, 0.36, 1.0], // Coral
    [0.15, 0.18, 0.24, 1.0], // Charcoal
];

const PANEL_RADIUS: f32 = 8.0;
const CONTROL_RADIUS: f32 = 4.0;
const PANEL_PADDING: f32 = 10.0;
const SECTION_GAP: f32 = 8.0;
const ITEM_GAP: f32 = 4.0;
const HEADER_HEIGHT: f32 = 18.0;
const SLIDER_ROW_HEIGHT: f32 = 30.0;
const TRACK_HEIGHT: f32 = 4.0;
const THUMB_DIAMETER: f32 = 10.0;
const SWATCH_ROW_HEIGHT: f32 = 22.0;
const BUTTON_HEIGHT: f32 = 24.0;
const LIGHT_HANDLE_RADIUS: f32 = 6.0;

/// Customizable display labels for [`LightDirectionPad3DDesc`] (English defaults).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightDirectionPad3DLabels<'a> {
    /// Panel title header.
    pub title: &'a str,
    /// Roughness slider label.
    pub roughness: &'a str,
    /// Metallic slider label.
    pub metallic: &'a str,
    /// Wireframe opacity slider label.
    pub wireframe_opacity: &'a str,
    /// Wireframe color swatch strip label.
    pub wireframe_color: &'a str,
    /// Surface texture mode section label.
    pub surface_texture: &'a str,
    /// Texture mode button: None.
    pub texture_none: &'a str,
    /// Texture mode button: Albedo.
    pub texture_albedo: &'a str,
    /// Texture mode button: MatCap.
    pub texture_matcap: &'a str,
}

impl Default for LightDirectionPad3DLabels<'static> {
    fn default() -> Self {
        Self {
            title: "Light & Surface",
            roughness: "Roughness",
            metallic: "Metallic",
            wireframe_opacity: "Wireframe Opacity",
            wireframe_color: "Wireframe Color",
            surface_texture: "Surface Texture",
            texture_none: "None",
            texture_albedo: "Albedo",
            texture_matcap: "MatCap",
        }
    }
}

/// Interactive sub-control parts of [`LightDirectionPad3DDesc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LightDirectionPadPart {
    /// 2D virtual hemisphere drag pad.
    HemispherePad,
    /// GGX roughness slider track (`0.04..=1.0`).
    RoughnessTrack,
    /// GGX metallic slider track (`0.0..=1.0`).
    MetallicTrack,
    /// Wireframe opacity slider track (`0.0..=1.0`).
    WireframeOpacityTrack,
    /// Preset wireframe color swatch (`0..6`).
    WireframeSwatch(u8),
    /// Surface texture mode button: `MeshSurfaceTextureSlot::None`.
    TextureNone,
    /// Surface texture mode button: `MeshSurfaceTextureSlot::Albedo(slot)`.
    TextureAlbedo,
    /// Surface texture mode button: `MeshSurfaceTextureSlot::MatCap(slot)`.
    TextureMatCap,
}

impl LightDirectionPadPart {
    /// Deterministic sub-node offset (`1..=13`) added to the pad base node id.
    #[must_use]
    pub const fn sub_id_offset(self) -> u64 {
        match self {
            Self::HemispherePad => 1,
            Self::RoughnessTrack => 2,
            Self::MetallicTrack => 3,
            Self::WireframeOpacityTrack => 4,
            Self::WireframeSwatch(idx) if idx < 6 => 5 + idx as u64,
            Self::WireframeSwatch(_) => 5,
            Self::TextureNone => 11,
            Self::TextureAlbedo => 12,
            Self::TextureMatCap => 13,
        }
    }

    /// Returns the deterministic hit-region node id for this sub-part under `base`.
    #[must_use]
    pub const fn hit_node(self, base: u64) -> u64 {
        base.wrapping_add(self.sub_id_offset())
    }

    /// Resolves a hit-region node id back to its [`LightDirectionPadPart`] if it belongs to `base`.
    #[must_use]
    pub const fn from_hit_node(base: u64, hit: u64) -> Option<Self> {
        match hit.wrapping_sub(base) {
            1 => Some(Self::HemispherePad),
            2 => Some(Self::RoughnessTrack),
            3 => Some(Self::MetallicTrack),
            4 => Some(Self::WireframeOpacityTrack),
            5 => Some(Self::WireframeSwatch(0)),
            6 => Some(Self::WireframeSwatch(1)),
            7 => Some(Self::WireframeSwatch(2)),
            8 => Some(Self::WireframeSwatch(3)),
            9 => Some(Self::WireframeSwatch(4)),
            10 => Some(Self::WireframeSwatch(5)),
            11 => Some(Self::TextureNone),
            12 => Some(Self::TextureAlbedo),
            13 => Some(Self::TextureMatCap),
            _ => None,
        }
    }

    /// Returns `true` when this part supports continuous pointer drag updates.
    #[must_use]
    pub const fn is_draggable(self) -> bool {
        matches!(
            self,
            Self::HemispherePad
                | Self::RoughnessTrack
                | Self::MetallicTrack
                | Self::WireframeOpacityTrack
        )
    }
}

/// Computed sub-control layout rectangles for [`LightDirectionPad3DDesc`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightDirectionPadLayout {
    /// Outer panel rectangle.
    pub panel_rect: Rect,
    /// Header title rectangle.
    pub header_rect: Rect,
    /// Square bounding rectangle of the circular virtual hemisphere pad.
    pub pad_rect: Rect,
    /// Roughness slider track hit rectangle.
    pub roughness_track: Rect,
    /// Metallic slider track hit rectangle.
    pub metallic_track: Rect,
    /// Wireframe opacity slider track hit rectangle.
    pub wireframe_opacity_track: Rect,
    /// 6 preset wireframe color swatch rectangles.
    pub wireframe_swatches: [Rect; 6],
    /// 3 surface texture mode buttons (`[None, Albedo, MatCap]`).
    pub texture_buttons: [Rect; 3],
}

impl LightDirectionPadLayout {
    /// Returns the hit/visual rectangle for a specific [`LightDirectionPadPart`].
    #[must_use]
    pub const fn rect_for_part(&self, part: LightDirectionPadPart) -> Rect {
        match part {
            LightDirectionPadPart::HemispherePad => self.pad_rect,
            LightDirectionPadPart::RoughnessTrack => self.roughness_track,
            LightDirectionPadPart::MetallicTrack => self.metallic_track,
            LightDirectionPadPart::WireframeOpacityTrack => self.wireframe_opacity_track,
            LightDirectionPadPart::WireframeSwatch(idx) if idx < 6 => {
                self.wireframe_swatches[idx as usize]
            }
            LightDirectionPadPart::WireframeSwatch(_) => self.wireframe_swatches[0],
            LightDirectionPadPart::TextureNone => self.texture_buttons[0],
            LightDirectionPadPart::TextureAlbedo => self.texture_buttons[1],
            LightDirectionPadPart::TextureMatCap => self.texture_buttons[2],
        }
    }
}

/// Descriptor for the standalone [`LightDirectionPad3D`] and surface material parameter panel.
#[derive(Debug, Clone, PartialEq)]
pub struct LightDirectionPad3DDesc<'a> {
    /// World-space direction toward the key light.
    pub key_light_dir: [f32; 3],
    /// GGX surface roughness in `[0.04, 1.0]`.
    pub roughness: f32,
    /// GGX surface metallic factor in `[0.0, 1.0]`.
    pub metallic: f32,
    /// Wireframe RGBA color.
    pub wireframe_color: [f32; 4],
    /// Wireframe opacity multiplier in `[0.0, 1.0]`.
    pub wireframe_opacity: f32,
    /// Active single-slot Bindless surface texture mode.
    pub surface_texture: MeshSurfaceTextureSlot,
    /// Bindless slot index used when switching to [`MeshSurfaceTextureSlot::Albedo`].
    pub albedo_slot: Option<u32>,
    /// Bindless slot index used when switching to [`MeshSurfaceTextureSlot::MatCap`].
    pub matcap_slot: Option<u32>,
    /// Whether to show the companion surface material controls below the light pad (default `true`).
    pub show_material_controls: bool,
    /// Customizable English/localized labels.
    pub labels: LightDirectionPad3DLabels<'a>,
    /// Currently hovered sub-control part, if any.
    pub hovered_part: Option<LightDirectionPadPart>,
    /// Currently pressed/dragged sub-control part, if any.
    pub active_part: Option<LightDirectionPadPart>,
    /// Whether interactive hit regions are emitted.
    pub interactive: bool,
    /// Diameter of the circular hemisphere pad in logical pixels (default `136.0`).
    pub pad_size: f32,
    /// Accessibility label for the panel group.
    pub alt: &'a str,
    /// Base draw-order key.
    pub z: u16,
}

impl Default for LightDirectionPad3DDesc<'static> {
    fn default() -> Self {
        Self::from_params(&MeshViewportParams::default())
    }
}

impl<'a> LightDirectionPad3DDesc<'a> {
    /// Creates a new light pad descriptor with the given key light direction and default material parameters.
    #[must_use]
    pub fn new(key_light_dir: [f32; 3]) -> Self {
        let defaults = MeshViewportParams::default();
        Self {
            key_light_dir,
            roughness: defaults.roughness,
            metallic: defaults.metallic,
            wireframe_color: defaults.wireframe_color,
            wireframe_opacity: defaults.wireframe_opacity,
            surface_texture: defaults.surface_texture,
            albedo_slot: None,
            matcap_slot: None,
            show_material_controls: true,
            labels: LightDirectionPad3DLabels::default(),
            hovered_part: None,
            active_part: None,
            interactive: true,
            pad_size: LIGHT_PAD_3D_DEFAULT_PAD_SIZE,
            alt: "3D Light Direction Pad",
            z: LIGHT_PAD_3D_DEFAULT_Z,
        }
    }

    /// Creates a descriptor populated directly from [`MeshViewportParams`].
    #[must_use]
    pub fn from_params(params: &MeshViewportParams) -> Self {
        let (albedo_slot, matcap_slot) = match params.surface_texture {
            MeshSurfaceTextureSlot::None => (None, None),
            MeshSurfaceTextureSlot::Albedo(slot) => (Some(slot), None),
            MeshSurfaceTextureSlot::MatCap(slot) => (None, Some(slot)),
        };
        Self {
            key_light_dir: params.key_light_dir,
            roughness: params.roughness,
            metallic: params.metallic,
            wireframe_color: params.wireframe_color,
            wireframe_opacity: params.wireframe_opacity,
            surface_texture: params.surface_texture,
            albedo_slot,
            matcap_slot,
            show_material_controls: true,
            labels: LightDirectionPad3DLabels::default(),
            hovered_part: None,
            active_part: None,
            interactive: true,
            pad_size: LIGHT_PAD_3D_DEFAULT_PAD_SIZE,
            alt: "3D Light Direction Pad",
            z: LIGHT_PAD_3D_DEFAULT_Z,
        }
    }

    /// Sets GGX surface roughness (clamped to `[0.04, 1.0]`).
    #[must_use]
    pub fn with_roughness(mut self, roughness: f32) -> Self {
        if roughness.is_finite() {
            self.roughness = roughness.clamp(LIGHT_PAD_MIN_ROUGHNESS, LIGHT_PAD_MAX_ROUGHNESS);
        }
        self
    }

    /// Sets GGX metallic factor (clamped to `[0.0, 1.0]`).
    #[must_use]
    pub fn with_metallic(mut self, metallic: f32) -> Self {
        if metallic.is_finite() {
            self.metallic = metallic.clamp(0.0, 1.0);
        }
        self
    }

    /// Sets wireframe RGBA color.
    #[must_use]
    pub const fn with_wireframe_color(mut self, color: [f32; 4]) -> Self {
        self.wireframe_color = color;
        self
    }

    /// Sets wireframe opacity multiplier (clamped to `[0.0, 1.0]`).
    #[must_use]
    pub fn with_wireframe_opacity(mut self, opacity: f32) -> Self {
        if opacity.is_finite() {
            self.wireframe_opacity = opacity.clamp(0.0, 1.0);
        }
        self
    }

    /// Sets the active single-slot surface texture binding.
    #[must_use]
    pub const fn with_surface_texture(mut self, slot: MeshSurfaceTextureSlot) -> Self {
        self.surface_texture = slot;
        self
    }

    /// Sets the Bindless slot index used when selecting `Albedo` mode.
    #[must_use]
    pub const fn with_albedo_slot(mut self, slot: u32) -> Self {
        self.albedo_slot = Some(slot);
        self
    }

    /// Sets the Bindless slot index used when selecting `MatCap` mode.
    #[must_use]
    pub const fn with_matcap_slot(mut self, slot: u32) -> Self {
        self.matcap_slot = Some(slot);
        self
    }

    /// Shows or hides the companion surface material controls below the light pad.
    #[must_use]
    pub const fn with_material_controls(mut self, show: bool) -> Self {
        self.show_material_controls = show;
        self
    }

    /// Sets custom display labels (for i18n customization).
    #[must_use]
    pub const fn with_labels(mut self, labels: LightDirectionPad3DLabels<'a>) -> Self {
        self.labels = labels;
        self
    }

    /// Sets the currently hovered sub-control part.
    #[must_use]
    pub const fn with_hovered_part(mut self, part: Option<LightDirectionPadPart>) -> Self {
        self.hovered_part = part;
        self
    }

    /// Sets the currently active/dragged sub-control part.
    #[must_use]
    pub const fn with_active_part(mut self, part: Option<LightDirectionPadPart>) -> Self {
        self.active_part = part;
        self
    }

    /// Enables or disables interactive hit regions.
    #[must_use]
    pub const fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// Sets the circular pad diameter in logical pixels.
    #[must_use]
    pub fn with_pad_size(mut self, size: f32) -> Self {
        self.pad_size = if size.is_finite() && size >= 48.0 {
            size
        } else {
            LIGHT_PAD_3D_DEFAULT_PAD_SIZE
        };
        self
    }

    /// Sets the accessibility label.
    #[must_use]
    pub const fn with_alt(mut self, alt: &'a str) -> Self {
        self.alt = alt;
        self
    }

    /// Sets the base draw-order key.
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// Resolves the Bindless slot index to emit when switching to `Albedo` mode.
    #[must_use]
    pub const fn resolved_albedo_slot(&self) -> u32 {
        if let Some(slot) = self.albedo_slot {
            slot
        } else if let MeshSurfaceTextureSlot::Albedo(slot) = self.surface_texture {
            slot
        } else {
            0
        }
    }

    /// Resolves the Bindless slot index to emit when switching to `MatCap` mode.
    #[must_use]
    pub const fn resolved_matcap_slot(&self) -> u32 {
        if let Some(slot) = self.matcap_slot {
            slot
        } else if let MeshSurfaceTextureSlot::MatCap(slot) = self.surface_texture {
            slot
        } else {
            0
        }
    }

    /// Returns the preferred logical height for this descriptor configuration.
    #[must_use]
    pub fn preferred_height(&self) -> f32 {
        let pad_h = self.pad_size.max(48.0);
        let base = PANEL_PADDING * 2.0 + HEADER_HEIGHT + SECTION_GAP + pad_h;
        if self.show_material_controls {
            base + SECTION_GAP
                + SLIDER_ROW_HEIGHT * 3.0
                + ITEM_GAP * 2.0
                + SECTION_GAP
                + HEADER_HEIGHT
                + ITEM_GAP
                + SWATCH_ROW_HEIGHT
                + SECTION_GAP
                + HEADER_HEIGHT
                + ITEM_GAP
                + BUTTON_HEIGHT
        } else {
            base
        }
    }
}

/// Maps a 2D point inside (or outside) `pad_rect` onto a normalized 3D unit light direction
/// vector on the upper hemisphere (`z >= LIGHT_PAD_MIN_Z_COMPONENT`).
///
/// Total and NaN-free: non-finite coordinates, degenerate `pad_rect`, or out-of-bounds points
/// always return a finite unit-length 3D vector (`|v| ≈ 1.0`).
#[must_use]
pub fn hemisphere_point_to_light_dir(local_pos: Vec2, pad_rect: Rect) -> [f32; 3] {
    let valid_rect = pad_rect.origin.x.is_finite()
        && pad_rect.origin.y.is_finite()
        && pad_rect.size.x.is_finite()
        && pad_rect.size.y.is_finite()
        && pad_rect.size.x > 1e-4
        && pad_rect.size.y > 1e-4;
    if !valid_rect || !local_pos.x.is_finite() || !local_pos.y.is_finite() {
        return [0.0, 0.0, 1.0];
    }

    let center = pad_rect.center();
    let radius = pad_rect.size.x.min(pad_rect.size.y) * 0.5;
    if !radius.is_finite() || radius <= 1e-4 {
        return [0.0, 0.0, 1.0];
    }

    let mut nx = (local_pos.x - center.x) / radius;
    let mut ny = (center.y - local_pos.y) / radius;
    if !nx.is_finite() || !ny.is_finite() {
        return [0.0, 0.0, 1.0];
    }

    let max_r_sq = 1.0 - LIGHT_PAD_MIN_Z_COMPONENT * LIGHT_PAD_MIN_Z_COMPONENT;
    let max_r = max_r_sq.sqrt();
    let r_sq = nx * nx + ny * ny;
    if !r_sq.is_finite() {
        return [0.0, 0.0, 1.0];
    }
    if r_sq > max_r_sq {
        let inv_r = r_sq.sqrt().recip();
        nx *= max_r * inv_r;
        ny *= max_r * inv_r;
    }

    let z = (1.0 - (nx * nx + ny * ny))
        .max(0.0)
        .sqrt()
        .max(LIGHT_PAD_MIN_Z_COMPONENT);
    let len = (nx * nx + ny * ny + z * z).sqrt();
    if !len.is_finite() || len <= 1e-6 {
        return [0.0, 0.0, 1.0];
    }
    [nx / len, ny / len, z / len]
}

/// Inverse projection from a 3D light direction vector to its 2D indicator position inside `pad_rect`.
///
/// Non-finite or zero-length direction vectors map safely to `pad_rect.center()`.
#[must_use]
pub fn light_dir_to_hemisphere_point(dir: [f32; 3], pad_rect: Rect) -> Vec2 {
    let center = pad_rect.center();
    let valid_rect = pad_rect.origin.x.is_finite()
        && pad_rect.origin.y.is_finite()
        && pad_rect.size.x.is_finite()
        && pad_rect.size.y.is_finite()
        && pad_rect.size.x > 1e-4
        && pad_rect.size.y > 1e-4;
    if !valid_rect || !dir.iter().all(|v| v.is_finite()) {
        return center;
    }

    let len_sq = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
    if !len_sq.is_finite() || len_sq <= 1e-12 {
        return center;
    }
    let inv_len = len_sq.sqrt().recip();
    let mut ux = dir[0] * inv_len;
    let mut uy = dir[1] * inv_len;

    let max_r = (1.0 - LIGHT_PAD_MIN_Z_COMPONENT * LIGHT_PAD_MIN_Z_COMPONENT).sqrt();
    let r_sq = ux * ux + uy * uy;
    if r_sq > max_r * max_r {
        let scale = max_r / r_sq.sqrt();
        ux *= scale;
        uy *= scale;
    }

    let radius = pad_rect.size.x.min(pad_rect.size.y) * 0.5;
    Vec2::new(center.x + ux * radius, center.y - uy * radius)
}

/// Computes deterministic sub-control rectangles for [`LightDirectionPad3DDesc`] within `rect`.
#[must_use]
pub fn compute_light_pad_layout(
    rect: Rect,
    desc: &LightDirectionPad3DDesc<'_>,
) -> LightDirectionPadLayout {
    let inner_x = rect.origin.x + PANEL_PADDING;
    let inner_w = (rect.size.x - PANEL_PADDING * 2.0).max(60.0);
    let mut y = rect.origin.y + PANEL_PADDING;

    let header_rect = Rect::new(inner_x, y, inner_w, HEADER_HEIGHT);
    y += HEADER_HEIGHT + SECTION_GAP;

    let pad_diameter = desc.pad_size.min(inner_w).max(48.0);
    let pad_x = inner_x + (inner_w - pad_diameter) * 0.5;
    let pad_rect = Rect::new(pad_x, y, pad_diameter, pad_diameter);
    y += pad_diameter + SECTION_GAP;

    let slider_track = |row_y: f32| -> Rect {
        Rect::new(inner_x, row_y + (SLIDER_ROW_HEIGHT - 14.0), inner_w, 14.0)
    };
    let roughness_track = slider_track(y);
    y += SLIDER_ROW_HEIGHT + ITEM_GAP;
    let metallic_track = slider_track(y);
    y += SLIDER_ROW_HEIGHT + ITEM_GAP;
    let wireframe_opacity_track = slider_track(y);
    y += SLIDER_ROW_HEIGHT + SECTION_GAP + HEADER_HEIGHT + ITEM_GAP;

    let swatch_w = ((inner_w - ITEM_GAP * 5.0) / 6.0).max(12.0);
    let mut wireframe_swatches = [Rect::ZERO; 6];
    for (idx, slot) in wireframe_swatches.iter_mut().enumerate() {
        *slot = Rect::new(
            inner_x + idx as f32 * (swatch_w + ITEM_GAP),
            y,
            swatch_w,
            SWATCH_ROW_HEIGHT,
        );
    }
    y += SWATCH_ROW_HEIGHT + SECTION_GAP + HEADER_HEIGHT + ITEM_GAP;

    let tex_w = ((inner_w - ITEM_GAP * 2.0) / 3.0).max(20.0);
    let texture_buttons = [
        Rect::new(inner_x, y, tex_w, BUTTON_HEIGHT),
        Rect::new(inner_x + tex_w + ITEM_GAP, y, tex_w, BUTTON_HEIGHT),
        Rect::new(inner_x + (tex_w + ITEM_GAP) * 2.0, y, tex_w, BUTTON_HEIGHT),
    ];

    LightDirectionPadLayout {
        panel_rect: rect,
        header_rect,
        pad_rect,
        roughness_track,
        metallic_track,
        wireframe_opacity_track,
        wireframe_swatches,
        texture_buttons,
    }
}

#[inline]
fn slider_fraction(pointer_pos: Vec2, track_rect: Rect) -> Option<f32> {
    if !pointer_pos.x.is_finite()
        || !pointer_pos.y.is_finite()
        || !track_rect.origin.x.is_finite()
        || !track_rect.size.x.is_finite()
        || track_rect.size.x <= 1e-4
    {
        return None;
    }
    Some(((pointer_pos.x - track_rect.origin.x) / track_rect.size.x).clamp(0.0, 1.0))
}

/// Maps an interaction on a known [`LightDirectionPadPart`] to a [`Viewport3DEvent`].
#[must_use]
pub fn light_pad_event_for_part(
    part: LightDirectionPadPart,
    pointer_pos: Vec2,
    rect: Rect,
    desc: &LightDirectionPad3DDesc<'_>,
) -> Option<Viewport3DEvent> {
    if !desc.show_material_controls && part != LightDirectionPadPart::HemispherePad {
        return None;
    }
    let layout = compute_light_pad_layout(rect, desc);
    match part {
        LightDirectionPadPart::HemispherePad => Some(Viewport3DEvent::SetKeyLightDir(
            hemisphere_point_to_light_dir(pointer_pos, layout.pad_rect),
        )),
        LightDirectionPadPart::RoughnessTrack => {
            let t = slider_fraction(pointer_pos, layout.roughness_track)?;
            let roughness =
                LIGHT_PAD_MIN_ROUGHNESS + t * (LIGHT_PAD_MAX_ROUGHNESS - LIGHT_PAD_MIN_ROUGHNESS);
            Some(Viewport3DEvent::SetRoughness(roughness))
        }
        LightDirectionPadPart::MetallicTrack => {
            let t = slider_fraction(pointer_pos, layout.metallic_track)?;
            Some(Viewport3DEvent::SetMetallic(t))
        }
        LightDirectionPadPart::WireframeOpacityTrack => {
            let t = slider_fraction(pointer_pos, layout.wireframe_opacity_track)?;
            Some(Viewport3DEvent::SetWireframeOpacity(t))
        }
        LightDirectionPadPart::WireframeSwatch(idx) => {
            let swatch = WIREFRAME_COLOR_SWATCHES.get(idx as usize)?;
            Some(Viewport3DEvent::SetWireframeColor(*swatch))
        }
        LightDirectionPadPart::TextureNone => Some(Viewport3DEvent::SetSurfaceTextureSlot(
            MeshSurfaceTextureSlot::None,
        )),
        LightDirectionPadPart::TextureAlbedo => Some(Viewport3DEvent::SetSurfaceTextureSlot(
            MeshSurfaceTextureSlot::Albedo(desc.resolved_albedo_slot()),
        )),
        LightDirectionPadPart::TextureMatCap => Some(Viewport3DEvent::SetSurfaceTextureSlot(
            MeshSurfaceTextureSlot::MatCap(desc.resolved_matcap_slot()),
        )),
    }
}

/// Maps a click or drag interaction on a sub-hit node of [`LightDirectionPad3DDesc`]
/// directly to a [`Viewport3DEvent`].
#[must_use]
pub fn light_pad_event_for_interaction(
    base: u64,
    hit_node: u64,
    pointer_pos: Vec2,
    rect: Rect,
    desc: &LightDirectionPad3DDesc<'_>,
) -> Option<Viewport3DEvent> {
    let part = LightDirectionPadPart::from_hit_node(base, hit_node)?;
    light_pad_event_for_part(part, pointer_pos, rect, desc)
}

#[inline]
fn rgba_f32_to_u8(rgba: [f32; 4]) -> [u8; 4] {
    [
        (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[inline]
fn color_matches(a: [f32; 4], b: [f32; 4]) -> bool {
    (a[0] - b[0]).abs() < 0.03 && (a[1] - b[1]).abs() < 0.03 && (a[2] - b[2]).abs() < 0.03
}

/// Emits the standalone [`LightDirectionPad3D`] widget without glyph shaping.
#[must_use]
pub fn emit_light_direction_pad_3d(
    node: u64,
    rect: Rect,
    desc: &LightDirectionPad3DDesc<'_>,
    state: ControlState,
) -> WidgetOutput {
    emit_light_direction_pad_3d_with_shaper(node, rect, desc, state, |_, _, _| Vec::new())
}

/// Emits the standalone [`LightDirectionPad3D`] widget with an external glyph shaper
/// for crisp labels and readouts.
#[must_use]
pub fn emit_light_direction_pad_3d_with_shaper<F>(
    node: u64,
    rect: Rect,
    desc: &LightDirectionPad3DDesc<'_>,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let valid_rect = rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.x.is_finite()
        && rect.size.y.is_finite()
        && rect.size.x > 4.0
        && rect.size.y > 4.0;
    if !valid_rect {
        return WidgetOutput::default();
    }

    let opacity = if state.disabled { 0.45 } else { 1.0 };
    let layout = compute_light_pad_layout(rect, desc);
    let base_z = desc.z;
    let ctrl_z = base_z.saturating_add(1);
    let reticle_z = base_z.saturating_add(2);
    let fg_z = base_z.saturating_add(3);

    let mut primitives = Vec::with_capacity(48);
    let mut payloads: Vec<GpuPayload> = Vec::new();
    let mut sub_hits = Vec::with_capacity(13);

    // Outer panel container.
    let mut panel = outlined(
        rect,
        PANEL_RADIUS,
        Token::SURFACE_RAISED,
        Token::OUTLINE,
        1.0,
        0.0,
        base_z,
    );
    panel.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(base_z, opacity);
    primitives.push(panel);

    let title_quads = shape(desc.labels.title, layout.header_rect.origin, 12.0);
    glyphs_with_opacity(
        &title_quads,
        Token::TEXT_PRIMARY,
        opacity,
        fg_z,
        &mut primitives,
        &mut payloads,
    );

    // 1. Virtual hemisphere pad (analytic disc + elevation rings + crosshairs + light dot).
    let pad_rect = layout.pad_rect;
    let center = pad_rect.center();
    let radius = pad_rect.size.x.min(pad_rect.size.y) * 0.5;
    let pad_hot = desc.hovered_part == Some(LightDirectionPadPart::HemispherePad)
        || desc.active_part == Some(LightDirectionPadPart::HemispherePad);
    let pad_border = if pad_hot {
        Token::OUTLINE_STRONG
    } else {
        Token::OUTLINE
    };
    let mut disc = outlined(
        pad_rect,
        radius,
        Token::SURFACE_SUNKEN,
        pad_border,
        1.25,
        0.0,
        ctrl_z,
    );
    disc.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(ctrl_z, opacity);
    primitives.push(disc);

    // Analytic concentric elevation rings at 30 deg (r = 0.866) and 60 deg (r = 0.5).
    for ring_scale in [0.5_f32, 0.866_025_4_f32] {
        arc_stroke(
            [center.x, center.y],
            (radius * ring_scale).max(2.0),
            0.0,
            core::f32::consts::TAU,
            1.0,
            Token::DIVIDER,
            0.55 * opacity,
            reticle_z,
            &mut primitives,
            &mut payloads,
        );
    }

    // Azimuth crosshair lines.
    polyline_stroke(
        &[
            [center.x - radius + 4.0, center.y],
            [center.x + radius - 4.0, center.y],
        ],
        1.0,
        Token::DIVIDER,
        0.5 * opacity,
        reticle_z,
        &mut primitives,
        &mut payloads,
    );
    polyline_stroke(
        &[
            [center.x, center.y - radius + 4.0],
            [center.x, center.y + radius - 4.0],
        ],
        1.0,
        Token::DIVIDER,
        0.5 * opacity,
        reticle_z,
        &mut primitives,
        &mut payloads,
    );

    // Light direction ray and handle dot.
    let light_pt = light_dir_to_hemisphere_point(desc.key_light_dir, pad_rect);
    polyline_stroke(
        &[[center.x, center.y], [light_pt.x, light_pt.y]],
        1.75,
        Token::ACCENT,
        0.85 * opacity,
        reticle_z,
        &mut primitives,
        &mut payloads,
    );
    let handle_r = if pad_hot {
        LIGHT_HANDLE_RADIUS + 1.5
    } else {
        LIGHT_HANDLE_RADIUS
    };
    let handle_rect = Rect::new(
        light_pt.x - handle_r,
        light_pt.y - handle_r,
        handle_r * 2.0,
        handle_r * 2.0,
    );
    let mut handle = instance(
        handle_rect,
        [handle_r; 4],
        Token::WARNING,
        if pad_hot {
            Token::TEXT_PRIMARY
        } else {
            Token::ON_ACCENT
        },
        1.5,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        fg_z,
    );
    handle.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(fg_z, opacity);
    primitives.push(handle);

    let active_interactive = desc.interactive && !state.disabled;
    if active_interactive {
        sub_hits.push(
            HitRegion::new(
                LightDirectionPadPart::HemispherePad.hit_node(node),
                CONTROL_LAYER,
                u32::from(fg_z),
                pad_rect,
            )
            .with_shape(Shape::Rounded {
                radii: [radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Grab),
        );
    }

    // 2. Companion surface material parameter controls.
    if desc.show_material_controls {
        let mut emit_slider = |part: LightDirectionPadPart,
                               track_rect: Rect,
                               label: &str,
                               value_text: &str,
                               frac: f32| {
            let label_origin = Vec2::new(track_rect.origin.x, track_rect.origin.y - 16.0);
            let label_quads = shape(label, label_origin, 11.0);
            glyphs_with_opacity(
                &label_quads,
                Token::TEXT_SECONDARY,
                opacity,
                fg_z,
                &mut primitives,
                &mut payloads,
            );
            let value_origin = Vec2::new(
                track_rect.origin.x + track_rect.size.x - 36.0,
                track_rect.origin.y - 16.0,
            );
            let value_quads = shape(value_text, value_origin, 11.0);
            glyphs_with_opacity(
                &value_quads,
                Token::TEXT_PRIMARY,
                opacity,
                fg_z,
                &mut primitives,
                &mut payloads,
            );

            let clamped = frac.clamp(0.0, 1.0);
            let bar_y = track_rect.origin.y + (track_rect.size.y - TRACK_HEIGHT) * 0.5;
            let bar_rect = Rect::new(track_rect.origin.x, bar_y, track_rect.size.x, TRACK_HEIGHT);
            let mut bg = surface(bar_rect, TRACK_HEIGHT * 0.5, Token::CONTROL_TRACK, ctrl_z);
            bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(ctrl_z, opacity);
            primitives.push(bg);

            let fill_w = track_rect.size.x * clamped;
            if fill_w > 0.5 {
                let fill_rect = Rect::new(track_rect.origin.x, bar_y, fill_w, TRACK_HEIGHT);
                let mut fill = surface(fill_rect, TRACK_HEIGHT * 0.5, Token::ACCENT, reticle_z);
                fill.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(reticle_z, opacity);
                primitives.push(fill);
            }

            let hot = desc.hovered_part == Some(part) || desc.active_part == Some(part);
            let thumb_r = if hot {
                THUMB_DIAMETER * 0.5 + 1.0
            } else {
                THUMB_DIAMETER * 0.5
            };
            let thumb_cx = track_rect.origin.x + track_rect.size.x * clamped;
            let thumb_cy = track_rect.origin.y + track_rect.size.y * 0.5;
            let thumb_rect = Rect::new(
                thumb_cx - thumb_r,
                thumb_cy - thumb_r,
                thumb_r * 2.0,
                thumb_r * 2.0,
            );
            let mut thumb = instance(
                thumb_rect,
                [thumb_r; 4],
                Token::CONTROL_THUMB,
                Token::ACCENT,
                1.5,
                0.0,
                PrimType::RoundedRect,
                SubElement::Content,
                fg_z,
            );
            thumb.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(fg_z, opacity);
            primitives.push(thumb);

            if active_interactive {
                sub_hits.push(
                    HitRegion::new(
                        part.hit_node(node),
                        CONTROL_LAYER,
                        u32::from(fg_z),
                        track_rect,
                    )
                    .with_shape(Shape::Rect)
                    .with_cursor(CursorKind::Pointer),
                );
            }
        };

        let roughness_frac = (desc.roughness - LIGHT_PAD_MIN_ROUGHNESS)
            / (LIGHT_PAD_MAX_ROUGHNESS - LIGHT_PAD_MIN_ROUGHNESS);
        emit_slider(
            LightDirectionPadPart::RoughnessTrack,
            layout.roughness_track,
            desc.labels.roughness,
            &format!("{:.2}", desc.roughness),
            roughness_frac,
        );
        emit_slider(
            LightDirectionPadPart::MetallicTrack,
            layout.metallic_track,
            desc.labels.metallic,
            &format!("{:.2}", desc.metallic),
            desc.metallic,
        );
        emit_slider(
            LightDirectionPadPart::WireframeOpacityTrack,
            layout.wireframe_opacity_track,
            desc.labels.wireframe_opacity,
            &format!("{:.2}", desc.wireframe_opacity),
            desc.wireframe_opacity,
        );

        // Wireframe color swatch label & swatches.
        let swatch_label_origin = Vec2::new(
            layout.wireframe_swatches[0].origin.x,
            layout.wireframe_swatches[0].origin.y - HEADER_HEIGHT - ITEM_GAP,
        );
        let swatch_quads = shape(desc.labels.wireframe_color, swatch_label_origin, 11.0);
        glyphs_with_opacity(
            &swatch_quads,
            Token::TEXT_SECONDARY,
            opacity,
            fg_z,
            &mut primitives,
            &mut payloads,
        );

        for (idx, rgba) in WIREFRAME_COLOR_SWATCHES.iter().enumerate() {
            let sw_rect = layout.wireframe_swatches[idx];
            let part = LightDirectionPadPart::WireframeSwatch(idx as u8);
            let selected = color_matches(desc.wireframe_color, *rgba);
            let hot = desc.hovered_part == Some(part) || desc.active_part == Some(part);

            let mut swatch_fill = surface_colored(
                sw_rect,
                CONTROL_RADIUS,
                SpanColor::Rgba(rgba_f32_to_u8(*rgba)),
                ctrl_z,
            );
            swatch_fill.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(ctrl_z, opacity);
            primitives.push(swatch_fill);

            let border_tok = if selected {
                Token::TEXT_PRIMARY
            } else if hot {
                Token::OUTLINE_STRONG
            } else {
                Token::OUTLINE
            };
            let mut border = outlined(
                sw_rect,
                CONTROL_RADIUS,
                Token::NONE,
                border_tok,
                if selected { 2.0 } else { 1.0 },
                0.0,
                reticle_z,
            );
            border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(reticle_z, opacity);
            primitives.push(border);

            if active_interactive {
                sub_hits.push(
                    HitRegion::new(part.hit_node(node), CONTROL_LAYER, u32::from(fg_z), sw_rect)
                        .with_shape(Shape::Rounded {
                            radii: [CONTROL_RADIUS; 4],
                            corner_n: 2.0,
                        })
                        .with_cursor(CursorKind::Pointer),
                );
            }
        }

        // Single-slot surface texture mode selector (`None` / `Albedo` / `MatCap`).
        let tex_label_origin = Vec2::new(
            layout.texture_buttons[0].origin.x,
            layout.texture_buttons[0].origin.y - HEADER_HEIGHT - ITEM_GAP,
        );
        let tex_quads = shape(desc.labels.surface_texture, tex_label_origin, 11.0);
        glyphs_with_opacity(
            &tex_quads,
            Token::TEXT_SECONDARY,
            opacity,
            fg_z,
            &mut primitives,
            &mut payloads,
        );

        let tex_items = [
            (
                LightDirectionPadPart::TextureNone,
                desc.labels.texture_none,
                matches!(desc.surface_texture, MeshSurfaceTextureSlot::None),
            ),
            (
                LightDirectionPadPart::TextureAlbedo,
                desc.labels.texture_albedo,
                matches!(desc.surface_texture, MeshSurfaceTextureSlot::Albedo(_)),
            ),
            (
                LightDirectionPadPart::TextureMatCap,
                desc.labels.texture_matcap,
                matches!(desc.surface_texture, MeshSurfaceTextureSlot::MatCap(_)),
            ),
        ];

        for (idx, (part, label, selected)) in tex_items.iter().enumerate() {
            let btn_rect = layout.texture_buttons[idx];
            let hot = desc.hovered_part == Some(*part);
            let active = desc.active_part == Some(*part);
            let (fill, border, text_tok) = if *selected {
                (Token::ACCENT, Token::ACCENT, Token::ON_ACCENT)
            } else if active {
                (Token::PRESSED, Token::OUTLINE_STRONG, Token::TEXT_PRIMARY)
            } else if hot {
                (Token::HOVER, Token::OUTLINE_STRONG, Token::TEXT_PRIMARY)
            } else {
                (Token::SURFACE_SUNKEN, Token::OUTLINE, Token::TEXT_PRIMARY)
            };
            let mut btn = outlined(btn_rect, CONTROL_RADIUS, fill, border, 1.0, 0.0, ctrl_z);
            btn.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(ctrl_z, opacity);
            primitives.push(btn);

            let text_origin = Vec2::new(
                btn_rect.origin.x + 6.0,
                btn_rect.origin.y + (btn_rect.size.y - 11.0) * 0.5,
            );
            let quads = shape(label, text_origin, 11.0);
            glyphs_with_opacity(
                &quads,
                text_tok,
                opacity,
                fg_z,
                &mut primitives,
                &mut payloads,
            );

            if active_interactive {
                sub_hits.push(
                    HitRegion::new(
                        part.hit_node(node),
                        CONTROL_LAYER,
                        u32::from(fg_z),
                        btn_rect,
                    )
                    .with_shape(Shape::Rounded {
                        radii: [CONTROL_RADIUS; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                );
            }
        }
    }

    let a11y = A11yNode::new(Role::Group, desc.alt.to_owned(), rect).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        sub_hits: sub_hits.into(),
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}
