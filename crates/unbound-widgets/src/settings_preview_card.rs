
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_asset::{AssetId, VideoSurfaceHandle};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuClipNode, GpuPayload, GpuPrimitiveInstance,
    ImageChannelMask, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_math::color::linear_to_srgb;
use unbound_math::{Color, Rect, Vec2, f16};
use unbound_theme::{
    BackdropPreference, BackgroundFit, BackgroundMode, DEFAULT_BACKGROUND_BLUR_STRENGTH,
    DEFAULT_BACKGROUND_SCRIM_STRENGTH, DEFAULT_SOLID_BACKGROUND_COLOR, LiveMotionSettings,
    SurfaceRecipe, SurfaceRole, SurfaceStyle, ThemeKind, Token, background_blur_radius,
    compute_readability_scrim_for_surface,
};

use crate::ergonomics::{TextCtx, UiWidget};
use crate::image::{ImageAssetResolver, ObjectFit, ResolvedImage, fit_image};
use crate::live_motion::resolve_live_motion_renderer;
use crate::primitive::{instance, outlined};
use crate::{ControlState, WidgetOutput};

pub const SETTINGS_PREVIEW_CARD_WIDTH: f32 = 264.0;

pub const SETTINGS_PREVIEW_CARD_HEIGHT: f32 = 148.0;

pub const SETTINGS_PREVIEW_CARD_RADIUS: f32 = 8.0;

pub const SETTINGS_PREVIEW_WINDOW_RADIUS: f32 = 6.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PreviewBackdropVisual {
    #[default]
    None,
    StaticImage(AssetId),
    VideoSurface(VideoSurfaceHandle),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PreviewThemeMode {
    Single(ThemeKind),
    TriSplit,
}

impl Default for PreviewThemeMode {
    fn default() -> Self {
        Self::Single(ThemeKind::Dark)
    }
}

const HIGH_CONTRAST_ACCENT_RGBA: [u8; 4] = [255, 230, 0, 255];

const HIGH_CONTRAST_BORDER_RGBA: [u8; 4] = [255, 255, 255, 255];

const TRI_SPLIT_DIVIDER_RGBA: [u8; 4] = [200, 206, 216, 140];

#[must_use]
pub const fn background_fit_to_object_fit(fit: BackgroundFit) -> ObjectFit {
    match fit {
        BackgroundFit::Fill | BackgroundFit::Span => ObjectFit::Cover,
        BackgroundFit::Fit => ObjectFit::Contain,
        BackgroundFit::Stretch => ObjectFit::Fill,
        BackgroundFit::Tile | BackgroundFit::Center => ObjectFit::None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsPreviewCardDesc {
    pub theme_kind: ThemeKind,
    pub theme_mode: PreviewThemeMode,
    pub accent_color: Color,
    pub background_mode: BackgroundMode,
    pub solid_color: Color,
    pub transparency_enabled: bool,
    pub surface_style: SurfaceStyle,
    pub backdrop_kind: BackdropPreference,
    pub backdrop_strength: f32,
    pub live_motion: LiveMotionSettings,
    pub live_motion_time_secs: f32,
    pub live_motion_reduced_motion: bool,
    pub background_fit: BackgroundFit,
    pub background_opacity: f32,
    pub show_accent_on_title_bar: bool,
    pub backdrop_visual: PreviewBackdropVisual,
    pub blurred_backdrop_asset: Option<AssetId>,
    pub scrim_strength: f32,
    pub blur_strength: f32,
    pub backdrop_label: Option<String>,
    pub width: f32,
    pub height: f32,
    pub z: u16,
}

impl Default for SettingsPreviewCardDesc {
    fn default() -> Self {
        Self {
            theme_kind: ThemeKind::Dark,
            theme_mode: PreviewThemeMode::Single(ThemeKind::Dark),
            accent_color: Color::from_hex(0x00_78D4),
            background_mode: BackgroundMode::None,
            solid_color: Color::from_hex(DEFAULT_SOLID_BACKGROUND_COLOR),
            transparency_enabled: true,
            surface_style: SurfaceStyle::Acrylic,
            backdrop_kind: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            live_motion: LiveMotionSettings::default(),
            live_motion_time_secs: 0.0,
            live_motion_reduced_motion: false,
            background_fit: BackgroundFit::Fill,
            background_opacity: 1.0,
            show_accent_on_title_bar: false,
            backdrop_visual: PreviewBackdropVisual::None,
            blurred_backdrop_asset: None,
            scrim_strength: DEFAULT_BACKGROUND_SCRIM_STRENGTH,
            blur_strength: DEFAULT_BACKGROUND_BLUR_STRENGTH,
            backdrop_label: None,
            width: SETTINGS_PREVIEW_CARD_WIDTH,
            height: SETTINGS_PREVIEW_CARD_HEIGHT,
            z: 700,
        }
    }
}

impl SettingsPreviewCardDesc {
    #[must_use]
    pub fn new(theme_kind: ThemeKind, accent_color: Color) -> Self {
        Self {
            theme_kind,
            theme_mode: PreviewThemeMode::Single(theme_kind),
            accent_color,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn with_theme_mode(mut self, mode: PreviewThemeMode) -> Self {
        self.theme_mode = mode;
        if let PreviewThemeMode::Single(kind) = mode {
            self.theme_kind = kind;
        }
        self
    }

    #[must_use]
    pub const fn with_background_mode(mut self, mode: BackgroundMode) -> Self {
        self.background_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_solid_color(mut self, color: Color) -> Self {
        self.solid_color = color;
        self
    }

    #[must_use]
    pub const fn with_transparency(mut self, enabled: bool) -> Self {
        self.transparency_enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_surface_style(mut self, style: SurfaceStyle) -> Self {
        self.surface_style = style;
        self
    }

    #[must_use]
    pub const fn with_backdrop_kind(mut self, kind: BackdropPreference) -> Self {
        self.backdrop_kind = kind;
        self
    }

    #[must_use]
    pub fn with_backdrop_strength(mut self, strength: f32) -> Self {
        self.backdrop_strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    #[must_use]
    pub fn with_live_motion(mut self, settings: LiveMotionSettings) -> Self {
        self.live_motion = settings;
        self
    }

    #[must_use]
    pub fn with_live_motion_time(mut self, time_secs: f32) -> Self {
        self.live_motion_time_secs = if time_secs.is_finite() {
            time_secs.max(0.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub const fn with_live_motion_reduced_motion(mut self, reduced: bool) -> Self {
        self.live_motion_reduced_motion = reduced;
        self
    }

    #[must_use]
    pub const fn with_background_fit(mut self, fit: BackgroundFit) -> Self {
        self.background_fit = fit;
        self
    }

    #[must_use]
    pub fn with_background_opacity(mut self, opacity: f32) -> Self {
        self.background_opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    #[must_use]
    pub const fn with_show_accent_on_title_bar(mut self, enabled: bool) -> Self {
        self.show_accent_on_title_bar = enabled;
        self
    }

    #[must_use]
    pub const fn with_backdrop_visual(mut self, visual: PreviewBackdropVisual) -> Self {
        self.backdrop_visual = visual;
        self
    }

    #[must_use]
    pub const fn with_blurred_backdrop_asset(mut self, asset: Option<AssetId>) -> Self {
        self.blurred_backdrop_asset = asset;
        self
    }

    #[must_use]
    pub fn with_scrim_strength(mut self, strength: f32) -> Self {
        self.scrim_strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            DEFAULT_BACKGROUND_SCRIM_STRENGTH
        };
        self
    }

    #[must_use]
    pub fn with_blur_strength(mut self, strength: f32) -> Self {
        self.blur_strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            DEFAULT_BACKGROUND_BLUR_STRENGTH
        };
        self
    }

    #[must_use]
    pub fn with_backdrop_label(mut self, label: impl Into<String>) -> Self {
        self.backdrop_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.width = if width.is_finite() {
            width.max(1.0)
        } else {
            SETTINGS_PREVIEW_CARD_WIDTH
        };
        self.height = if height.is_finite() {
            height.max(1.0)
        } else {
            SETTINGS_PREVIEW_CARD_HEIGHT
        };
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn effective_size(&self) -> Vec2 {
        let w = if self.width.is_finite() && self.width > 0.0 {
            self.width
        } else {
            SETTINGS_PREVIEW_CARD_WIDTH
        };
        let h = if self.height.is_finite() && self.height > 0.0 {
            self.height
        } else {
            SETTINGS_PREVIEW_CARD_HEIGHT
        };
        Vec2::new(w, h)
    }

    #[must_use]
    pub fn mini_window_rect(rect: Rect) -> Rect {
        let pad_x = (rect.width() * 0.045).clamp(4.0, 14.0);
        let pad_top = (rect.height() * 0.08).clamp(4.0, 14.0);
        let taskbar_h = (rect.height() * 0.10).clamp(6.0, 14.0);
        let max_w = (rect.width() - pad_x * 2.0).max(0.0);
        let max_h = (rect.height() - pad_top - taskbar_h - 6.0).max(0.0);
        let win_w = (rect.width() * 0.56).min(max_w);
        let win_h = (rect.height() * 0.66).min(max_h);
        let win_x = (rect.max().x - pad_x - win_w).max(rect.origin.x);
        let win_y = (rect.origin.y + pad_top).min(rect.max().y - win_h);
        Rect::new(win_x, win_y, win_w, win_h)
    }
}

fn color_to_srgb8(color: Color) -> [u8; 4] {
    let channel_u8 = |linear: f32| -> u8 {
        if !linear.is_finite() {
            return 0;
        }
        (linear_to_srgb(linear.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0).round() as u8
    };
    let alpha_u8 = if color.a.is_finite() {
        (color.a.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        255
    };
    [
        channel_u8(color.r),
        channel_u8(color.g),
        channel_u8(color.b),
        alpha_u8,
    ]
}

fn mix_rgba8(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let k = t.clamp(0.0, 1.0);
    let lerp = |u: u8, v: u8| -> u8 { (f32::from(u) * (1.0 - k) + f32::from(v) * k).round() as u8 };
    [
        lerp(a[0], b[0]),
        lerp(a[1], b[1]),
        lerp(a[2], b[2]),
        lerp(a[3], b[3]),
    ]
}

#[allow(clippy::too_many_arguments)]
fn push_rgba_linear(
    rect: Rect,
    radii: [f32; 4],
    p0: [f32; 2],
    p1: [f32; 2],
    start_rgba: [u8; 4],
    end_rgba: [u8; 4],
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let payload_idx = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
    payloads.push(GpuPayload::gradient_linear_rgba(
        p0, p1, start_rgba, end_rgba, 1.0,
    ));
    let mut prim = instance(
        rect,
        radii,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::GRADIENT_LINEAR).bits(),
    );
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(prim);
}

#[allow(clippy::too_many_arguments)]
fn push_rgba_solid(
    rect: Rect,
    radii: [f32; 4],
    rgba: [u8; 4],
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    push_rgba_linear(
        rect,
        radii,
        [0.0, 0.5],
        [1.0, 0.5],
        rgba,
        rgba,
        opacity,
        z,
        primitives,
        payloads,
    );
}

#[allow(clippy::too_many_arguments)]
fn push_rgba_radial(
    rect: Rect,
    radii: [f32; 4],
    center_rgba: [u8; 4],
    edge_rgba: [u8; 4],
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let payload_idx = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
    payloads.push(GpuPayload::gradient_radial_rgba(
        [0.5, 0.5],
        [0.5, 0.5],
        center_rgba,
        edge_rgba,
        1.2,
    ));
    let mut prim = instance(
        rect,
        radii,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::GRADIENT_RADIAL).bits(),
    );
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(prim);
}

fn resolve_backdrop_palette(
    theme_kind: ThemeKind,
    desc: &SettingsPreviewCardDesc,
    accent_rgba: [u8; 4],
) -> ([u8; 4], [u8; 4], [u8; 4], [u8; 4], f32) {
    let solid_rgba = color_to_srgb8(desc.solid_color.with_alpha(1.0));
    match desc.background_mode {
        BackgroundMode::SolidColor => {
            let neutral = match theme_kind {
                ThemeKind::Light => [243, 243, 243, 255],
                ThemeKind::Dark => [32, 32, 32, 255],
                ThemeKind::HighContrast => [0, 0, 0, 255],
            };
            let blended = mix_rgba8(neutral, solid_rgba, desc.background_opacity.clamp(0.0, 1.0));
            (blended, blended, accent_rgba, blended, 0.0)
        }
        BackgroundMode::None if desc.backdrop_kind == BackdropPreference::None => {
            let neutral = match theme_kind {
                ThemeKind::Light => [243, 243, 243, 255],
                ThemeKind::Dark => [32, 32, 32, 255],
                ThemeKind::HighContrast => [0, 0, 0, 255],
            };
            (neutral, neutral, accent_rgba, neutral, 0.0)
        }
        BackgroundMode::None => match theme_kind {
            ThemeKind::Light => (
                mix_rgba8([180, 214, 248, 255], accent_rgba, 0.16),
                mix_rgba8([228, 240, 252, 255], accent_rgba, 0.08),
                mix_rgba8([90, 166, 244, 210], accent_rgba, 0.45),
                mix_rgba8([120, 188, 250, 170], accent_rgba, 0.30),
                0.85,
            ),
            ThemeKind::Dark => (
                mix_rgba8([12, 22, 46, 255], accent_rgba, 0.14),
                mix_rgba8([28, 56, 108, 255], accent_rgba, 0.22),
                mix_rgba8([48, 122, 218, 210], accent_rgba, 0.55),
                mix_rgba8([24, 72, 146, 180], accent_rgba, 0.35),
                0.90,
            ),
            ThemeKind::HighContrast => (
                [0, 0, 0, 255],
                [18, 18, 18, 255],
                accent_rgba,
                [32, 32, 32, 255],
                0.0,
            ),
        },
        BackgroundMode::LiveMotion => {
            let renderer = resolve_live_motion_renderer(&desc.live_motion.preset_id);
            let palette = renderer.fallback_palette(theme_kind, accent_rgba, &desc.live_motion);
            (
                palette.start_rgba,
                palette.end_rgba,
                palette.glow_rgba,
                palette.accent_rgba,
                palette.deco_opacity,
            )
        }
        BackgroundMode::Picture => {
            let sky_top = match theme_kind {
                ThemeKind::Light => mix_rgba8([120, 178, 232, 255], accent_rgba, 0.24),
                ThemeKind::Dark => mix_rgba8([22, 36, 68, 255], accent_rgba, 0.28),
                ThemeKind::HighContrast => [8, 8, 8, 255],
            };
            let horizon = match theme_kind {
                ThemeKind::Light => mix_rgba8([236, 206, 176, 255], solid_rgba, 0.25),
                ThemeKind::Dark => mix_rgba8([62, 52, 92, 255], solid_rgba, 0.30),
                ThemeKind::HighContrast => [24, 24, 24, 255],
            };
            let glow = mix_rgba8([244, 196, 132, 200], accent_rgba, 0.35);
            let ridge = mix_rgba8([44, 86, 118, 215], solid_rgba, 0.40);
            let deco_opacity = if theme_kind == ThemeKind::HighContrast {
                0.0
            } else {
                0.88
            };
            (sky_top, horizon, glow, ridge, deco_opacity)
        }
        BackgroundMode::Slideshow => {
            let start = match theme_kind {
                ThemeKind::Light => mix_rgba8([156, 214, 204, 255], accent_rgba, 0.22),
                ThemeKind::Dark => mix_rgba8([26, 48, 62, 255], accent_rgba, 0.24),
                ThemeKind::HighContrast => [10, 10, 10, 255],
            };
            let end = match theme_kind {
                ThemeKind::Light => mix_rgba8([218, 196, 240, 255], accent_rgba, 0.18),
                ThemeKind::Dark => mix_rgba8([68, 42, 92, 255], accent_rgba, 0.26),
                ThemeKind::HighContrast => [26, 26, 26, 255],
            };
            let glow = mix_rgba8([126, 210, 226, 195], accent_rgba, 0.40);
            let wave = mix_rgba8([154, 122, 214, 185], accent_rgba, 0.35);
            let deco_opacity = if theme_kind == ThemeKind::HighContrast {
                0.0
            } else {
                0.85
            };
            (start, end, glow, wave, deco_opacity)
        }
        BackgroundMode::Video => {
            let start = match theme_kind {
                ThemeKind::Light => mix_rgba8([142, 168, 224, 255], accent_rgba, 0.25),
                ThemeKind::Dark => mix_rgba8([18, 22, 42, 255], accent_rgba, 0.22),
                ThemeKind::HighContrast => [6, 6, 6, 255],
            };
            let end = match theme_kind {
                ThemeKind::Light => mix_rgba8([212, 184, 232, 255], accent_rgba, 0.20),
                ThemeKind::Dark => mix_rgba8([52, 28, 76, 255], accent_rgba, 0.28),
                ThemeKind::HighContrast => [22, 22, 22, 255],
            };
            let glow = mix_rgba8([112, 164, 244, 200], accent_rgba, 0.45);
            let wave = mix_rgba8([188, 108, 214, 185], accent_rgba, 0.35);
            let deco_opacity = if theme_kind == ThemeKind::HighContrast {
                0.0
            } else {
                0.86
            };
            (start, end, glow, wave, deco_opacity)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_resolved_image(
    target_rect: Rect,
    radii: [f32; 4],
    image: ResolvedImage,
    sample_uv: Rect,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let mapped_sample = if image.rotate_ccw90 {
        Rect::new(
            1.0 - sample_uv.max().y,
            sample_uv.origin.x,
            sample_uv.height(),
            sample_uv.width(),
        )
    } else {
        sample_uv
    };
    let uv = Rect::new(
        image.uv.origin.x + mapped_sample.origin.x * image.uv.width(),
        image.uv.origin.y + mapped_sample.origin.y * image.uv.height(),
        mapped_sample.width() * image.uv.width(),
        mapped_sample.height() * image.uv.height(),
    );
    let payload_idx = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
    payloads.push(
        GpuPayload::image_sampled(
            [uv.origin.x, uv.origin.y],
            [uv.max().x, uv.max().y],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Linear,
            false,
        )
        .with_image_rotate_ccw90(image.rotate_ccw90),
    );
    let mut prim = instance(
        target_rect,
        radii,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Image,
        SubElement::Content,
        z,
    );
    prim.border_token_or_tex = image.layer;
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(prim);
}

#[must_use]
pub fn emit_settings_preview_card(desc: &SettingsPreviewCardDesc, rect: Rect) -> WidgetOutput {
    render_settings_preview_card_with_assets(desc, rect, None, None, None)
}

fn outlined_rgba(
    rect: Rect,
    radius: f32,
    border_rgba: [u8; 4],
    border_width: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let mut prim = outlined(rect, radius, Token::NONE, Token::NONE, border_width, 0.0, z);
    prim.border_token_or_tex = pack_rgba8(border_rgba);
    prim.border_width = f16::f32_to_f16(border_width.max(0.0));
    let flags = PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_BORDER);
    prim.prim_type_and_flags =
        GpuPrimitiveInstance::pack_type(PrimType::RoundedRect, BlendMode::Normal, flags.bits());
    prim
}

fn tri_split_clip_nodes(rect: Rect, card_radius: f32) -> [GpuClipNode; 3] {
    let x0 = rect.origin.x;
    let third = rect.width() / 3.0;
    let x1 = x0 + third;
    let x2 = x0 + third * 2.0;
    let x3 = rect.max().x;
    let y0 = rect.origin.y;
    let y1 = rect.max().y;
    let rounded_rect = rect.to_center_half();
    let radii = [f16::f32_to_f16(card_radius.max(0.0)); 4];
    let make_slice = |min_x: f32, max_x: f32| {
        let mut node = GpuClipNode::from_aabb([min_x, y0, max_x, y1]);
        if radii != [0; 4] {
            node.rounded_clip_0 = rounded_rect;
            node.radii_0 = radii;
        }
        node
    };
    [make_slice(x0, x1), make_slice(x1, x2), make_slice(x2, x3)]
}

#[allow(clippy::too_many_arguments)]
fn emit_theme_foreground_layers(
    desc: &SettingsPreviewCardDesc,
    theme_kind: ThemeKind,
    rect: Rect,
    card_radius: f32,
    accent_rgba: [u8; 4],
    scrim_strength: f32,
    z: u16,
    clip_idx: u32,
    use_direct_border_rgba: bool,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let slice_start = primitives.len();

    let effective_scrim = if desc.background_mode.is_custom_media() {
        scrim_strength
    } else {
        0.0
    };
    let card_recipe = SurfaceRecipe::resolve(
        theme_kind,
        desc.surface_style,
        SurfaceRole::Card,
        desc.transparency_enabled,
    );
    let overlay_recipe = SurfaceRecipe::resolve(
        theme_kind,
        desc.surface_style,
        SurfaceRole::Overlay,
        desc.transparency_enabled,
    );
    let (scrim_color, scrim_alpha) = compute_readability_scrim_for_surface(
        theme_kind,
        desc.surface_style,
        desc.transparency_enabled,
        effective_scrim,
    );
    let scrim_rgba = if theme_kind == ThemeKind::HighContrast {
        [0, 0, 0, 255]
    } else {
        color_to_srgb8(scrim_color.with_alpha(1.0))
    };
    let effective_accent = if theme_kind == ThemeKind::HighContrast {
        HIGH_CONTRAST_ACCENT_RGBA
    } else {
        accent_rgba
    };
    let allow_translucent = desc.transparency_enabled
        && desc.surface_style.uses_transparency()
        && theme_kind != ThemeKind::HighContrast;

    let taskbar_h = (rect.height() * 0.10).clamp(6.0, 14.0).min(rect.height());
    let taskbar_rect = Rect::new(
        rect.origin.x,
        rect.max().y - taskbar_h,
        rect.width(),
        taskbar_h,
    );
    let taskbar_alpha = if allow_translucent {
        (scrim_alpha * 0.92).clamp(0.45, 0.96)
    } else {
        1.0
    };
    push_rgba_solid(
        taskbar_rect,
        [0.0, 0.0, card_radius, card_radius],
        scrim_rgba,
        taskbar_alpha,
        z + 2,
        primitives,
        payloads,
    );

    let icon_size = (taskbar_h * 0.48).clamp(2.0, 6.0);
    let icon_gap = (icon_size * 0.75).max(2.0);
    let icons_total_w = icon_size * 2.0 + icon_gap;
    let icon_y = taskbar_rect.origin.y + (taskbar_h - icon_size) * 0.5;
    let icon_x0 = rect.origin.x + (rect.width() - icons_total_w) * 0.5;
    push_rgba_solid(
        Rect::new(icon_x0, icon_y, icon_size, icon_size),
        [1.5; 4],
        effective_accent,
        1.0,
        z + 3,
        primitives,
        payloads,
    );
    let neutral_ink_rgba = match theme_kind {
        ThemeKind::Light => [92, 92, 96, 220],
        ThemeKind::Dark => [196, 200, 208, 200],
        ThemeKind::HighContrast => [255, 255, 255, 255],
    };
    push_rgba_solid(
        Rect::new(icon_x0 + icon_size + icon_gap, icon_y, icon_size, icon_size),
        [1.5; 4],
        neutral_ink_rgba,
        if theme_kind == ThemeKind::HighContrast {
            1.0
        } else {
            0.85
        },
        z + 3,
        primitives,
        payloads,
    );

    let win_rect = SettingsPreviewCardDesc::mini_window_rect(rect);
    let win_radius = SETTINGS_PREVIEW_WINDOW_RADIUS
        .min(win_rect.width() * 0.5)
        .min(win_rect.height() * 0.5);
    let win_body_alpha = if theme_kind == ThemeKind::HighContrast
        || card_recipe.fill_opacity >= 0.999
        || (desc.backdrop_kind == BackdropPreference::None
            && desc.background_mode == BackgroundMode::None)
    {
        1.0
    } else if matches!(desc.surface_style, SurfaceStyle::Translucent) {
        (scrim_alpha * 1.06).clamp(0.45, 0.86)
    } else {
        scrim_alpha
    };
    push_rgba_solid(
        win_rect,
        [win_radius; 4],
        scrim_rgba,
        win_body_alpha,
        z + 5,
        primitives,
        payloads,
    );

    let direct_border_rgba = match theme_kind {
        ThemeKind::HighContrast => HIGH_CONTRAST_BORDER_RGBA,
        ThemeKind::Dark if desc.show_accent_on_title_bar => accent_rgba,
        ThemeKind::Light if desc.show_accent_on_title_bar => accent_rgba,
        ThemeKind::Dark => [255, 255, 255, 42],
        ThemeKind::Light => [0, 0, 0, 32],
    };
    let win_border_token = match theme_kind {
        ThemeKind::HighContrast => Token::OUTLINE_STRONG,
        ThemeKind::Light | ThemeKind::Dark if desc.show_accent_on_title_bar => Token::PRIMARY,
        ThemeKind::Light | ThemeKind::Dark => Token::CARD_BORDER,
    };
    if theme_kind == ThemeKind::HighContrast {
        primitives.push(outlined_rgba(
            win_rect,
            win_radius,
            HIGH_CONTRAST_BORDER_RGBA,
            1.5,
            z + 6,
        ));
    } else if use_direct_border_rgba {
        primitives.push(outlined_rgba(
            win_rect,
            win_radius,
            direct_border_rgba,
            1.0,
            z + 6,
        ));
    } else {
        primitives.push(outlined(
            win_rect,
            win_radius,
            Token::NONE,
            win_border_token,
            1.0,
            0.0,
            z + 6,
        ));
    }

    let inner_pad_x = (win_rect.width() * 0.08).clamp(4.0, 12.0);
    let inner_pad_y = (win_rect.height() * 0.10).clamp(4.0, 10.0);
    let content_x = win_rect.origin.x + inner_pad_x;
    let content_w = (win_rect.width() - inner_pad_x * 2.0).max(0.0);

    let indicator_w = (content_w * 0.05).clamp(2.0, 4.0).min(content_w);
    let indicator_h = (win_rect.height() * 0.14).clamp(4.0, 12.0);
    let title_y = win_rect.origin.y + inner_pad_y;
    push_rgba_solid(
        Rect::new(content_x, title_y, indicator_w, indicator_h),
        [indicator_w * 0.5; 4],
        effective_accent,
        1.0,
        z + 7,
        primitives,
        payloads,
    );

    let title_x = content_x + indicator_w + 5.0_f32.min(content_w * 0.1);
    let title_h = (win_rect.height() * 0.075).clamp(2.5, 6.0);
    let title_w = ((content_w - (title_x - content_x)) * 0.58).max(0.0);
    let title_bar_rgba = if desc.show_accent_on_title_bar && theme_kind != ThemeKind::HighContrast {
        accent_rgba
    } else {
        match theme_kind {
            ThemeKind::Light => [42, 42, 46, 220],
            ThemeKind::Dark => [232, 234, 240, 225],
            ThemeKind::HighContrast => [255, 255, 255, 255],
        }
    };
    push_rgba_solid(
        Rect::new(
            title_x,
            title_y + (indicator_h - title_h) * 0.5,
            title_w,
            title_h,
        ),
        [title_h * 0.5; 4],
        title_bar_rgba,
        if theme_kind == ThemeKind::HighContrast {
            1.0
        } else {
            0.95
        },
        z + 7,
        primitives,
        payloads,
    );

    let line_h = (win_rect.height() * 0.055).clamp(2.0, 4.5);
    let line_gap = (win_rect.height() * 0.075).clamp(3.0, 7.5);
    let line_start_y = title_y + indicator_h + (win_rect.height() * 0.11).clamp(4.0, 11.0);
    let skeleton_rgba = match theme_kind {
        ThemeKind::Light => [110, 114, 122, 165],
        ThemeKind::Dark => [164, 170, 180, 155],
        ThemeKind::HighContrast => [230, 230, 230, 255],
    };
    let line1_rect = Rect::new(content_x, line_start_y, content_w * 0.84, line_h);
    let line2_rect = Rect::new(
        content_x,
        line_start_y + line_h + line_gap,
        content_w * 0.66,
        line_h,
    );
    let line3_rect = Rect::new(
        content_x,
        line_start_y + (line_h + line_gap) * 2.0,
        content_w * 0.48,
        line_h,
    );
    push_rgba_solid(
        line1_rect,
        [line_h * 0.5; 4],
        skeleton_rgba,
        if theme_kind == ThemeKind::HighContrast {
            1.0
        } else {
            0.92
        },
        z + 7,
        primitives,
        payloads,
    );
    push_rgba_solid(
        line2_rect,
        [line_h * 0.5; 4],
        skeleton_rgba,
        if theme_kind == ThemeKind::HighContrast {
            0.92
        } else {
            0.78
        },
        z + 7,
        primitives,
        payloads,
    );
    push_rgba_solid(
        line3_rect,
        [line_h * 0.5; 4],
        skeleton_rgba,
        if theme_kind == ThemeKind::HighContrast {
            0.84
        } else {
            0.64
        },
        z + 7,
        primitives,
        payloads,
    );

    let btn_w = (content_w * 0.34).clamp(14.0, 44.0).min(content_w);
    let btn_h = (win_rect.height() * 0.15)
        .clamp(6.0, 14.0)
        .min(win_rect.height() * 0.35);
    let btn_rect = Rect::new(
        (win_rect.max().x - inner_pad_x - btn_w).max(win_rect.origin.x),
        (win_rect.max().y - inner_pad_y - btn_h).max(win_rect.origin.y),
        btn_w,
        btn_h,
    );
    push_rgba_solid(
        btn_rect,
        [(btn_h * 0.3).min(4.0); 4],
        effective_accent,
        1.0,
        z + 8,
        primitives,
        payloads,
    );

    let shadow_rgba = match theme_kind {
        ThemeKind::Light => [12, 16, 24, 180],
        ThemeKind::Dark => [0, 0, 0, 220],
        ThemeKind::HighContrast => [0, 0, 0, 0],
    };
    let win_shadow_alpha = if theme_kind == ThemeKind::HighContrast {
        0.0
    } else {
        (0.24 * card_recipe.shadow_scale).clamp(0.0, 1.0)
    };
    let win_shadow_y = (win_rect.origin.y + 2.0).min(rect.max().y - win_rect.height());
    push_rgba_solid(
        Rect::new(
            win_rect.origin.x,
            win_shadow_y,
            win_rect.width(),
            win_rect.height(),
        ),
        [win_radius; 4],
        shadow_rgba,
        win_shadow_alpha,
        z + 4,
        primitives,
        payloads,
    );

    let top_highlight_alpha = if card_recipe.top_highlight_token != Token::NONE {
        match theme_kind {
            ThemeKind::Light => 0.65,
            ThemeKind::Dark => 0.38,
            ThemeKind::HighContrast => 0.0,
        }
    } else {
        0.0
    };
    let hl_inset = (win_radius * 0.5).min(win_rect.width() * 0.25);
    push_rgba_solid(
        Rect::new(
            win_rect.origin.x + hl_inset,
            win_rect.origin.y + 1.0_f32.min(win_rect.height() * 0.25),
            (win_rect.width() - hl_inset * 2.0).max(0.0),
            1.0_f32.min(win_rect.height()),
        ),
        [0.5; 4],
        [255, 255, 255, 255],
        top_highlight_alpha,
        z + 6,
        primitives,
        payloads,
    );

    let overlay_w = (rect.width() * 0.34).min((rect.width() - 8.0).max(0.0));
    let overlay_h = (rect.height() * 0.28).min((rect.height() - taskbar_h - 8.0).max(0.0));
    let overlay_x = (rect.origin.x + rect.width() * 0.14).min(rect.max().x - overlay_w);
    let overlay_y = (rect.max().y - taskbar_h - overlay_h - 6.0)
        .max(rect.origin.y)
        .min(rect.max().y - overlay_h);
    let overlay_rect = Rect::new(overlay_x, overlay_y, overlay_w, overlay_h);
    let overlay_radius = 4.0_f32.min(overlay_w * 0.5).min(overlay_h * 0.5);
    let overlay_shadow_alpha = if theme_kind == ThemeKind::HighContrast {
        0.0
    } else {
        (0.28 * overlay_recipe.shadow_scale).clamp(0.0, 1.0)
    };
    let overlay_shadow_y = (overlay_rect.origin.y + 2.0).min(rect.max().y - overlay_rect.height());
    push_rgba_solid(
        Rect::new(
            overlay_rect.origin.x,
            overlay_shadow_y,
            overlay_rect.width(),
            overlay_rect.height(),
        ),
        [overlay_radius; 4],
        shadow_rgba,
        overlay_shadow_alpha,
        z + 8,
        primitives,
        payloads,
    );
    let overlay_rgba = if theme_kind == ThemeKind::HighContrast {
        [0, 0, 0, 255]
    } else if overlay_recipe.acrylic_preset.is_some() {
        match theme_kind {
            ThemeKind::Light => [248, 250, 255, 255],
            ThemeKind::Dark => [44, 48, 58, 255],
            ThemeKind::HighContrast => [0, 0, 0, 255],
        }
    } else {
        scrim_rgba
    };
    let overlay_body_alpha =
        if theme_kind == ThemeKind::HighContrast || overlay_recipe.fill_opacity >= 0.999 {
            1.0
        } else if overlay_recipe.acrylic_preset.is_some() {
            0.62
        } else {
            overlay_recipe.fill_opacity
        };
    push_rgba_solid(
        overlay_rect,
        [overlay_radius; 4],
        overlay_rgba,
        overlay_body_alpha,
        z + 9,
        primitives,
        payloads,
    );
    if theme_kind == ThemeKind::HighContrast {
        primitives.push(outlined_rgba(
            overlay_rect,
            overlay_radius,
            HIGH_CONTRAST_BORDER_RGBA,
            1.5,
            z + 10,
        ));
    } else if use_direct_border_rgba {
        primitives.push(outlined_rgba(
            overlay_rect,
            overlay_radius,
            direct_border_rgba,
            1.0,
            z + 10,
        ));
    } else {
        primitives.push(outlined(
            overlay_rect,
            overlay_radius,
            Token::NONE,
            win_border_token,
            1.0,
            0.0,
            z + 10,
        ));
    }

    if clip_idx != CLIP_NONE {
        for prim in &mut primitives[slice_start..] {
            prim.clip_idx = clip_idx;
        }
    }
}

#[must_use]
pub fn render_settings_preview_card_with_assets(
    desc: &SettingsPreviewCardDesc,
    rect: Rect,
    resolver: Option<&dyn ImageAssetResolver>,
    resolved_video: Option<ResolvedImage>,
    resolved_video_blurred: Option<ResolvedImage>,
) -> WidgetOutput {
    if !rect.width().is_finite()
        || !rect.height().is_finite()
        || rect.width() <= 0.0
        || rect.height() <= 0.0
    {
        return WidgetOutput::default();
    }

    let z = desc.z;
    let card_radius = SETTINGS_PREVIEW_CARD_RADIUS
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5);
    let accent_rgba = color_to_srgb8(desc.accent_color.with_alpha(1.0));
    let bg_theme_kind = match desc.theme_mode {
        PreviewThemeMode::Single(kind) => kind,
        PreviewThemeMode::TriSplit => desc.theme_kind,
    };
    let (bg_start, bg_end, bloom_rgba, ridge_rgba, base_deco_opacity) =
        resolve_backdrop_palette(bg_theme_kind, desc, accent_rgba);
    let strength_scale = if matches!(
        desc.backdrop_kind,
        BackdropPreference::None | BackdropPreference::Transparent
    ) {
        1.0
    } else {
        0.25 + 0.75 * desc.backdrop_strength.clamp(0.0, 1.0)
    };
    let raw_deco_opacity = (base_deco_opacity * strength_scale).clamp(0.0, 1.0);

    let resolved_outer_image = if matches!(
        desc.background_mode,
        BackgroundMode::SolidColor | BackgroundMode::LiveMotion
    ) || (desc.background_mode == BackgroundMode::None
        && desc.backdrop_kind == BackdropPreference::None)
    {
        None
    } else {
        match desc.backdrop_visual {
            PreviewBackdropVisual::None => None,
            PreviewBackdropVisual::StaticImage(id) => resolver.and_then(|r| r.resolve(id)),
            PreviewBackdropVisual::VideoSurface(_) => resolved_video,
        }
    };
    let deco_opacity = if resolved_outer_image.is_some() {
        0.0
    } else {
        raw_deco_opacity
    };

    let scrim_strength = if desc.scrim_strength.is_finite() {
        desc.scrim_strength.clamp(0.0, 1.0)
    } else {
        DEFAULT_BACKGROUND_SCRIM_STRENGTH
    };
    let bg_opacity = if desc.background_opacity.is_finite() {
        desc.background_opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };

    let is_tri_split = matches!(desc.theme_mode, PreviewThemeMode::TriSplit);
    let mut primitives = Vec::with_capacity(if is_tri_split { 58 } else { 22 });
    let mut payloads = Vec::with_capacity(if is_tri_split { 52 } else { 18 });
    let mut clips = Vec::with_capacity(if is_tri_split { 3 } else { 0 });

    push_rgba_linear(
        rect,
        [card_radius; 4],
        [0.0, 0.0],
        [1.0, 1.0],
        bg_start,
        bg_end,
        1.0,
        z,
        &mut primitives,
        &mut payloads,
    );

    let bloom_w = (rect.width() * 0.58).max(1.0);
    let bloom_h = (rect.height() * 0.68).max(1.0);
    let bloom_rect = Rect::new(
        rect.origin.x + rect.width() * 0.04,
        rect.origin.y + rect.height() * 0.14,
        bloom_w.min(rect.width()),
        bloom_h.min(rect.height()),
    );
    push_rgba_radial(
        bloom_rect,
        [bloom_h.min(bloom_w) * 0.5; 4],
        bloom_rgba,
        [bloom_rgba[0], bloom_rgba[1], bloom_rgba[2], 0],
        deco_opacity,
        z + 1,
        &mut primitives,
        &mut payloads,
    );

    let ridge_w = (rect.width() * 0.48).max(1.0);
    let ridge_h = (rect.height() * 0.34).max(1.0);
    let ridge_rect = Rect::new(
        rect.origin.x + rect.width() * 0.08,
        rect.max().y - ridge_h - (rect.height() * 0.11).min(14.0),
        ridge_w.min(rect.width() * 0.8),
        ridge_h.min(rect.height() * 0.5),
    );
    push_rgba_linear(
        ridge_rect,
        [ridge_h * 0.45; 4],
        [0.0, 0.0],
        [1.0, 1.0],
        ridge_rgba,
        [ridge_rgba[0], ridge_rgba[1], ridge_rgba[2], 32],
        deco_opacity * 0.85,
        z + 1,
        &mut primitives,
        &mut payloads,
    );

    if desc.background_mode == BackgroundMode::LiveMotion {
        let renderer = resolve_live_motion_renderer(&desc.live_motion.preset_id);
        let lm_ctx = crate::live_motion::LiveMotionRenderContext {
            rect,
            theme_kind: bg_theme_kind,
            accent_rgba,
            settings: &desc.live_motion,
            time_secs: desc.live_motion_time_secs,
            opacity: desc.background_opacity.clamp(0.0, 1.0),
            z_base: z + 2,
            reduced_motion: desc.live_motion_reduced_motion,
            is_preview: true,
        };
        renderer.emit_scene(&lm_ctx, &mut primitives, &mut payloads);
    }

    match desc.theme_mode {
        PreviewThemeMode::Single(theme_kind) => {
            emit_theme_foreground_layers(
                desc,
                theme_kind,
                rect,
                card_radius,
                accent_rgba,
                scrim_strength,
                z,
                CLIP_NONE,
                false,
                &mut primitives,
                &mut payloads,
            );
        }
        PreviewThemeMode::TriSplit => {
            let slice_clips = tri_split_clip_nodes(rect, card_radius);
            clips.extend_from_slice(&slice_clips);
            for (slice_idx, theme_kind) in
                [ThemeKind::Dark, ThemeKind::Light, ThemeKind::HighContrast]
                    .into_iter()
                    .enumerate()
            {
                emit_theme_foreground_layers(
                    desc,
                    theme_kind,
                    rect,
                    card_radius,
                    accent_rgba,
                    scrim_strength,
                    z,
                    slice_idx as u32,
                    true,
                    &mut primitives,
                    &mut payloads,
                );
            }

            let divider_w = 1.0_f32.min(rect.width());
            let max_div_x = (rect.max().x - divider_w).max(rect.origin.x);
            let div_x1 = (rect.origin.x + rect.width() / 3.0 - 0.5).clamp(rect.origin.x, max_div_x);
            let div_x2 =
                (rect.origin.x + rect.width() * (2.0 / 3.0) - 0.5).clamp(rect.origin.x, max_div_x);
            for div_x in [div_x1, div_x2] {
                push_rgba_solid(
                    Rect::new(div_x, rect.origin.y, divider_w, rect.height()),
                    [0.0; 4],
                    TRI_SPLIT_DIVIDER_RGBA,
                    0.55,
                    z + 10,
                    &mut primitives,
                    &mut payloads,
                );
            }
        }
    }

    primitives.push(outlined(
        rect,
        card_radius,
        Token::NONE,
        Token::CARD_BORDER,
        1.0,
        0.0,
        z + 11,
    ));

    let object_fit = background_fit_to_object_fit(desc.background_fit);
    if let Some(outer_img) = resolved_outer_image {
        let fitted = fit_image(rect, outer_img.size, object_fit);
        push_resolved_image(
            fitted.rect,
            [card_radius; 4],
            outer_img,
            fitted.uv,
            bg_opacity,
            z + 1,
            &mut primitives,
            &mut payloads,
        );
    }

    let allow_blurred_window_backdrop = desc.transparency_enabled
        && desc.surface_style.uses_transparency()
        && !matches!(
            desc.theme_mode,
            PreviewThemeMode::Single(ThemeKind::HighContrast)
        )
        && match desc.background_mode {
            BackgroundMode::None => desc.backdrop_kind != BackdropPreference::None,
            BackgroundMode::SolidColor | BackgroundMode::LiveMotion => false,
            BackgroundMode::Picture | BackgroundMode::Slideshow | BackgroundMode::Video => {
                background_blur_radius(desc.blur_strength) > 0.0
            }
        };
    if allow_blurred_window_backdrop {
        let win_rect = SettingsPreviewCardDesc::mini_window_rect(rect);
        let win_radius = SETTINGS_PREVIEW_WINDOW_RADIUS
            .min(win_rect.width() * 0.5)
            .min(win_rect.height() * 0.5);
        let blurred_img = desc
            .blurred_backdrop_asset
            .and_then(|id| resolver.and_then(|r| r.resolve(id)))
            .or(resolved_video_blurred);
        if let Some(blur_img) = blurred_img {
            let fitted_outer = fit_image(rect, blur_img.size, object_fit);
            let rx0 = ((win_rect.origin.x - rect.origin.x) / rect.width()).clamp(0.0, 1.0);
            let ry0 = ((win_rect.origin.y - rect.origin.y) / rect.height()).clamp(0.0, 1.0);
            let rw = (win_rect.width() / rect.width()).clamp(0.0, 1.0 - rx0);
            let rh = (win_rect.height() / rect.height()).clamp(0.0, 1.0 - ry0);
            let sub_uv = Rect::new(
                fitted_outer.uv.origin.x + rx0 * fitted_outer.uv.width(),
                fitted_outer.uv.origin.y + ry0 * fitted_outer.uv.height(),
                rw * fitted_outer.uv.width(),
                rh * fitted_outer.uv.height(),
            );
            push_resolved_image(
                win_rect,
                [win_radius; 4],
                blur_img,
                sub_uv,
                bg_opacity,
                z + 4,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let label = desc
        .backdrop_label
        .as_deref()
        .unwrap_or("Personalization preview");
    let a11y = A11yNode::new(Role::Image, label, rect);

    WidgetOutput {
        primitives,
        payloads,
        clips,
        a11y: Some(a11y),
        ..WidgetOutput::default()
    }
}

impl UiWidget for SettingsPreviewCardDesc {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.effective_size()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        emit_settings_preview_card(self, rect)
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::{Color, Rect};
    use unbound_theme::{BackgroundMode, SurfaceStyle, ThemeKind};

    use crate::settings_preview_card::{
        SETTINGS_PREVIEW_CARD_HEIGHT, SETTINGS_PREVIEW_CARD_WIDTH, SettingsPreviewCardDesc,
        emit_settings_preview_card,
    };

    fn preview_rect() -> Rect {
        Rect::new(
            16.0,
            24.0,
            SETTINGS_PREVIEW_CARD_WIDTH,
            SETTINGS_PREVIEW_CARD_HEIGHT,
        )
    }

    fn assert_bounds_inside(outer: Rect, out: &crate::WidgetOutput) {
        assert!(!out.primitives.is_empty());
        for prim in &out.primitives {
            let x = prim.local_pos[0];
            let y = prim.local_pos[1];
            let w = prim.size[0];
            let h = prim.size[1];
            assert!(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite());
            assert!(w >= 0.0 && h >= 0.0);
            assert!(
                x >= outer.origin.x - 0.5
                    && y >= outer.origin.y - 0.5
                    && x + w <= outer.max().x + 0.5
                    && y + h <= outer.max().y + 0.5,
                "primitive rect ({x}, {y}, {w}, {h}) exceeded outer rect {outer:?}"
            );
        }
    }

    #[test]
    fn emits_valid_primitives_across_theme_kinds_background_modes_and_transparency() {
        let rect = preview_rect();
        let mut expected_base_count = None;
        let mut expected_live_motion_count = None;

        for theme_kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
            for mode in [
                BackgroundMode::None,
                BackgroundMode::Picture,
                BackgroundMode::SolidColor,
                BackgroundMode::Slideshow,
                BackgroundMode::LiveMotion,
                BackgroundMode::Video,
            ] {
                for transparency_enabled in [false, true] {
                    for surface_style in SurfaceStyle::ALL {
                        let desc =
                            SettingsPreviewCardDesc::new(theme_kind, Color::from_hex(0x00_78D4))
                                .with_background_mode(mode)
                                .with_solid_color(Color::from_hex(0x1F_3A5F))
                                .with_transparency(transparency_enabled)
                                .with_surface_style(surface_style)
                                .with_backdrop_label("Windows desktop preview");

                        let out = emit_settings_preview_card(&desc, rect);
                        assert_bounds_inside(rect, &out);
                        assert!(out.a11y.is_some());

                        for prim in &out.primitives {
                            if crate::WidgetOutput::primitive_uses_payload(prim) {
                                assert!(
                                    (prim.extra_payload_idx as usize) < out.payloads.len(),
                                    "payload index {} out of bounds {}",
                                    prim.extra_payload_idx,
                                    out.payloads.len()
                                );
                            }
                        }

                        if mode == BackgroundMode::LiveMotion {
                            match expected_live_motion_count {
                                Some(count) => assert_eq!(out.primitives.len(), count),
                                None => expected_live_motion_count = Some(out.primitives.len()),
                            }
                        } else {
                            match expected_base_count {
                                Some(count) => assert_eq!(out.primitives.len(), count),
                                None => expected_base_count = Some(out.primitives.len()),
                            }
                        }
                    }
                }
            }
        }
        assert!(
            expected_live_motion_count.unwrap() > expected_base_count.unwrap(),
            "LiveMotion should emit analytic scene primitives above the base preview card"
        );
    }

    #[test]
    fn surface_styles_reflect_distinct_opacity_highlight_and_shadow_in_preview_card() {
        let rect = preview_rect();
        let acrylic = emit_settings_preview_card(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_surface_style(SurfaceStyle::Acrylic),
            rect,
        );
        let solid = emit_settings_preview_card(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_surface_style(SurfaceStyle::Solid),
            rect,
        );
        let translucent = emit_settings_preview_card(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_surface_style(SurfaceStyle::Translucent),
            rect,
        );
        let flat = emit_settings_preview_card(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_surface_style(SurfaceStyle::Flat),
            rect,
        );

        assert!((acrylic.primitives[6].opacity() - 1.0).abs() < 0.02);
        assert!(acrylic.primitives[14].opacity() > 0.0);
        assert_eq!(acrylic.primitives[15].opacity(), 0.0);
        assert!(acrylic.primitives[17].opacity() < 0.9);

        assert!((solid.primitives[6].opacity() - 1.0).abs() < 0.02);
        assert!(solid.primitives[14].opacity() > 0.0);
        assert_eq!(solid.primitives[15].opacity(), 0.0);
        assert!((solid.primitives[17].opacity() - 1.0).abs() < 0.02);

        assert!((translucent.primitives[6].opacity() - 1.0).abs() < 0.02);
        assert!(translucent.primitives[14].opacity() > 0.0);
        assert_eq!(translucent.primitives[15].opacity(), 0.0);
        assert!(translucent.primitives[17].opacity() < 0.9);

        assert!((flat.primitives[6].opacity() - 1.0).abs() < 0.02);
        assert_eq!(flat.primitives[14].opacity(), 0.0);
        assert_eq!(flat.primitives[15].opacity(), 0.0);
        assert_eq!(flat.primitives[16].opacity(), 0.0);
        assert!((flat.primitives[17].opacity() - 1.0).abs() < 0.02);
    }

    #[test]
    fn transparency_toggle_changes_mini_window_scrim_opacity() {
        let rect = preview_rect();
        let opaque = emit_settings_preview_card(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_transparency(false),
            rect,
        );
        let translucent = emit_settings_preview_card(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_transparency(true),
            rect,
        );
        assert!((opaque.primitives[6].opacity() - 1.0).abs() < 0.02);
        assert!((translucent.primitives[6].opacity() - 1.0).abs() < 0.02);
        assert!((opaque.primitives[17].opacity() - 1.0).abs() < 0.02);
        assert!(translucent.primitives[17].opacity() < 0.9);
    }

    #[test]
    fn solid_color_mode_hides_decorative_bloom_layers() {
        let rect = preview_rect();
        let solid = emit_settings_preview_card(
            &SettingsPreviewCardDesc::default().with_background_mode(BackgroundMode::SolidColor),
            rect,
        );
        let desktop = emit_settings_preview_card(
            &SettingsPreviewCardDesc::default().with_background_mode(BackgroundMode::None),
            rect,
        );
        assert_eq!(solid.primitives[1].opacity(), 0.0);
        assert_eq!(solid.primitives[2].opacity(), 0.0);
        assert!(desktop.primitives[1].opacity() > 0.5);
    }

    #[test]
    fn degenerate_rect_returns_empty_output() {
        let desc = SettingsPreviewCardDesc::default();
        assert!(
            emit_settings_preview_card(&desc, Rect::ZERO)
                .primitives
                .is_empty()
        );
        assert!(
            emit_settings_preview_card(&desc, Rect::new(0.0, 0.0, -10.0, 50.0))
                .primitives
                .is_empty()
        );
    }

    #[test]
    fn real_static_and_video_handles_emit_image_primitives_and_accent_title_bar() {
        use unbound_asset::{AssetId, VideoSurfaceHandle};
        use unbound_gpu::data::PrimType;
        use unbound_math::Vec2;
        use unbound_theme::{BackdropPreference, BackgroundFit, Token};

        use crate::image::{ImageAssetResolver, ResolvedImage};
        use crate::settings_preview_card::{
            PreviewBackdropVisual, render_settings_preview_card_with_assets,
        };

        struct StubResolver;
        impl ImageAssetResolver for StubResolver {
            fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
                Some(ResolvedImage {
                    layer: id.0,
                    uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                    size: Vec2::new(1920.0, 1080.0),
                    rotate_ccw90: false,
                })
            }
        }

        let rect = preview_rect();
        let static_desc = SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
            .with_background_mode(BackgroundMode::Picture)
            .with_backdrop_kind(BackdropPreference::None)
            .with_blur_strength(0.5)
            .with_background_fit(BackgroundFit::Fill)
            .with_background_opacity(0.85)
            .with_show_accent_on_title_bar(true)
            .with_backdrop_visual(PreviewBackdropVisual::StaticImage(AssetId(7)))
            .with_blurred_backdrop_asset(Some(AssetId(8)));

        let static_out = render_settings_preview_card_with_assets(
            &static_desc,
            rect,
            Some(&StubResolver),
            None,
            None,
        );
        assert_bounds_inside(rect, &static_out);
        let image_prims: Vec<_> = static_out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .collect();
        assert_eq!(image_prims.len(), 2);
        assert_eq!(image_prims[0].border_token_or_tex, 7);
        assert_eq!(image_prims[1].border_token_or_tex, 8);
        assert_eq!(
            static_out.primitives[7].border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );

        let video_desc = SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
            .with_background_mode(BackgroundMode::Video)
            .with_backdrop_kind(BackdropPreference::None)
            .with_blur_strength(0.5)
            .with_backdrop_visual(PreviewBackdropVisual::VideoSurface(VideoSurfaceHandle(42)));
        let video_img = ResolvedImage {
            layer: 99,
            uv: Rect::new(0.0, 0.0, 1.0, 1.0),
            size: Vec2::new(1280.0, 720.0),
            rotate_ccw90: false,
        };
        let video_blur = ResolvedImage {
            layer: 100,
            ..video_img
        };
        let video_out = render_settings_preview_card_with_assets(
            &video_desc,
            rect,
            None,
            Some(video_img),
            Some(video_blur),
        );
        assert_bounds_inside(rect, &video_out);
        let video_prims: Vec<_> = video_out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .collect();
        assert_eq!(video_prims.len(), 2);
        assert_eq!(video_prims[0].border_token_or_tex, 99);
        assert_eq!(video_prims[1].border_token_or_tex, 100);
    }

    #[test]
    fn high_contrast_single_mode_uses_opaque_black_white_border_and_yellow_accent() {
        use unbound_gpu::data::{PrimFlags, pack_rgba8, unpack_rgba8};

        let rect = preview_rect();
        let desc =
            SettingsPreviewCardDesc::new(ThemeKind::HighContrast, Color::from_hex(0x00_78D4))
                .with_transparency(true)
                .with_surface_style(SurfaceStyle::Acrylic);
        let out = emit_settings_preview_card(&desc, rect);
        assert_bounds_inside(rect, &out);
        assert!(out.clips.is_empty());

        assert!((out.primitives[6].opacity() - 1.0).abs() < 0.01);
        let win_payload = out.payloads[out.primitives[6].extra_payload_idx as usize];
        assert_eq!(unpack_rgba8(win_payload.extra), [0, 0, 0, 255]);

        let border_prim = &out.primitives[7];
        let border_flags = (border_prim.prim_type_and_flags >> 16) as u16;
        assert_ne!(border_flags & PrimFlags::DIRECT_RGBA_BORDER.bits(), 0);
        assert_eq!(
            border_prim.border_token_or_tex,
            pack_rgba8([255, 255, 255, 255])
        );

        let btn_payload = out.payloads[out.primitives[13].extra_payload_idx as usize];
        assert_eq!(unpack_rgba8(btn_payload.extra), [255, 230, 0, 255]);
    }

    #[test]
    fn tri_split_emits_three_horizontal_clips_shared_backdrop_and_dividers() {
        use unbound_asset::AssetId;
        use unbound_gpu::data::{CLIP_NONE, GpuClipNode, PrimType, pack_rgba8, unpack_rgba8};
        use unbound_math::Vec2;
        use unbound_theme::BackdropPreference;

        use crate::image::{ImageAssetResolver, ResolvedImage};
        use crate::settings_preview_card::{
            PreviewBackdropVisual, PreviewThemeMode, render_settings_preview_card_with_assets,
        };

        struct StubResolver;
        impl ImageAssetResolver for StubResolver {
            fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
                Some(ResolvedImage {
                    layer: id.0,
                    uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                    size: Vec2::new(1920.0, 1080.0),
                    rotate_ccw90: false,
                })
            }
        }

        let rect = preview_rect();
        let desc = SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
            .with_theme_mode(PreviewThemeMode::TriSplit)
            .with_background_mode(BackgroundMode::Picture)
            .with_backdrop_kind(BackdropPreference::Mica)
            .with_blur_strength(0.5)
            .with_backdrop_visual(PreviewBackdropVisual::StaticImage(AssetId(11)))
            .with_blurred_backdrop_asset(Some(AssetId(12)));

        let out =
            render_settings_preview_card_with_assets(&desc, rect, Some(&StubResolver), None, None);
        assert_bounds_inside(rect, &out);

        assert_eq!(out.clips.len(), 3);
        let third = rect.width() / 3.0;
        let expected_edges = [
            (rect.origin.x, rect.origin.x + third),
            (rect.origin.x + third, rect.origin.x + third * 2.0),
            (rect.origin.x + third * 2.0, rect.max().x),
        ];
        for (idx, (min_x, max_x)) in expected_edges.into_iter().enumerate() {
            let clip = out.clips[idx];
            assert!((clip.aabb_clip[0] - min_x).abs() < 1e-3);
            assert!((clip.aabb_clip[1] - rect.origin.y).abs() < 1e-3);
            assert!((clip.aabb_clip[2] - max_x).abs() < 1e-3);
            assert!((clip.aabb_clip[3] - rect.max().y).abs() < 1e-3);
            assert_ne!(clip.radii_0, [0; 4]);
        }

        let image_prims: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .collect();
        assert_eq!(image_prims.len(), 2);
        assert_eq!(image_prims[0].border_token_or_tex, 11);
        assert_eq!(image_prims[0].clip_idx, CLIP_NONE);
        assert_eq!(image_prims[1].border_token_or_tex, 12);
        assert_eq!(image_prims[1].clip_idx, CLIP_NONE);

        let slice_counts: Vec<usize> = (0..3u32)
            .map(|c| out.primitives.iter().filter(|p| p.clip_idx == c).count())
            .collect();
        assert_eq!(slice_counts, vec![16, 16, 16]);

        let dark_win = out
            .primitives
            .iter()
            .filter(|p| p.clip_idx == 0)
            .nth(3)
            .expect("dark mini window");
        let light_win = out
            .primitives
            .iter()
            .filter(|p| p.clip_idx == 1)
            .nth(3)
            .expect("light mini window");
        let hc_win = out
            .primitives
            .iter()
            .filter(|p| p.clip_idx == 2)
            .nth(3)
            .expect("high-contrast mini window");
        let hc_border = out
            .primitives
            .iter()
            .filter(|p| p.clip_idx == 2)
            .nth(4)
            .expect("high-contrast mini window border");

        let dark_rgb = unpack_rgba8(out.payloads[dark_win.extra_payload_idx as usize].extra);
        let light_rgb = unpack_rgba8(out.payloads[light_win.extra_payload_idx as usize].extra);
        let hc_rgb = unpack_rgba8(out.payloads[hc_win.extra_payload_idx as usize].extra);
        assert!(
            light_rgb[0] > dark_rgb[0],
            "Light slice should be brighter than Dark slice"
        );
        assert_eq!(hc_rgb, [0, 0, 0, 255]);
        assert!((hc_win.opacity() - 1.0).abs() < 0.01);
        assert_eq!(
            hc_border.border_token_or_tex,
            pack_rgba8([255, 255, 255, 255])
        );

        let dividers: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| {
                p.clip_idx == CLIP_NONE
                    && (p.size[0] - 1.0).abs() < 1e-3
                    && (p.size[1] - rect.height()).abs() < 1e-3
            })
            .collect();
        assert_eq!(dividers.len(), 2);
        assert!((dividers[0].local_pos[0] + 0.5 - (rect.origin.x + third)).abs() < 1.0);
        assert!((dividers[1].local_pos[0] + 0.5 - (rect.origin.x + third * 2.0)).abs() < 1.0);

        let mut collector = crate::SceneCollector::default();
        let outer = Rect::new(0.0, 0.0, 1000.0, 1000.0);
        collector.push_clip(GpuClipNode::from_aabb(outer.to_min_max_array()), outer);
        collector.push(42, out);
        assert_eq!(collector.clips.len(), 4);
        assert!(collector.primitives.iter().any(|p| p.clip_idx == 1));
        assert!(collector.primitives.iter().any(|p| p.clip_idx == 2));
        assert!(collector.primitives.iter().any(|p| p.clip_idx == 3));
    }

    #[test]
    fn tri_split_keeps_constant_primitive_count_without_external_assets() {
        use crate::settings_preview_card::PreviewThemeMode;

        let rect = preview_rect();
        let mut expected_base = None;
        let mut expected_live_motion = None;
        for mode in [
            BackgroundMode::None,
            BackgroundMode::Picture,
            BackgroundMode::SolidColor,
            BackgroundMode::Slideshow,
            BackgroundMode::LiveMotion,
            BackgroundMode::Video,
        ] {
            for transparency in [false, true] {
                for style in SurfaceStyle::ALL {
                    let desc = SettingsPreviewCardDesc::default()
                        .with_theme_mode(PreviewThemeMode::TriSplit)
                        .with_background_mode(mode)
                        .with_transparency(transparency)
                        .with_surface_style(style);
                    let out = emit_settings_preview_card(&desc, rect);
                    assert_bounds_inside(rect, &out);
                    assert_eq!(out.clips.len(), 3);
                    if mode == BackgroundMode::LiveMotion {
                        match expected_live_motion {
                            Some(count) => assert_eq!(out.primitives.len(), count),
                            None => expected_live_motion = Some(out.primitives.len()),
                        }
                    } else {
                        match expected_base {
                            Some(count) => assert_eq!(out.primitives.len(), count),
                            None => expected_base = Some(out.primitives.len()),
                        }
                    }
                }
            }
        }
        assert!(
            expected_live_motion.unwrap() > expected_base.unwrap(),
            "LiveMotion tri-split should emit analytic scene primitives above the base preview card"
        );
    }

    #[test]
    fn follow_desktop_backdrop_none_uses_theme_neutral_solid_without_solid_color_pollution() {
        use unbound_asset::AssetId;
        use unbound_gpu::data::{PrimType, unpack_rgba8};
        use unbound_math::Vec2;
        use unbound_theme::BackdropPreference;

        use crate::image::{ImageAssetResolver, ResolvedImage};
        use crate::settings_preview_card::{
            PreviewBackdropVisual, render_settings_preview_card_with_assets,
        };

        struct StubResolver;
        impl ImageAssetResolver for StubResolver {
            fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
                Some(ResolvedImage {
                    layer: id.0,
                    uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                    size: Vec2::new(1920.0, 1080.0),
                    rotate_ccw90: false,
                })
            }
        }

        let rect = preview_rect();
        let expected_neutrals = [
            (ThemeKind::Dark, [32, 32, 32, 255]),
            (ThemeKind::Light, [243, 243, 243, 255]),
            (ThemeKind::HighContrast, [0, 0, 0, 255]),
        ];
        for (theme_kind, expected_rgba) in expected_neutrals {
            let desc = SettingsPreviewCardDesc::new(theme_kind, Color::from_hex(0x00_78D4))
                .with_background_mode(BackgroundMode::None)
                .with_backdrop_kind(BackdropPreference::None)
                .with_solid_color(Color::from_hex(0xFF_00AA))
                .with_scrim_strength(0.9)
                .with_blur_strength(0.8)
                .with_backdrop_visual(PreviewBackdropVisual::StaticImage(AssetId(5)))
                .with_blurred_backdrop_asset(Some(AssetId(6)));
            let out = render_settings_preview_card_with_assets(
                &desc,
                rect,
                Some(&StubResolver),
                None,
                None,
            );
            assert_bounds_inside(rect, &out);
            let bg_payload = out.payloads[out.primitives[0].extra_payload_idx as usize];
            assert_eq!(unpack_rgba8(bg_payload.extra), expected_rgba);
            assert_eq!(out.primitives[1].opacity(), 0.0);
            assert_eq!(out.primitives[2].opacity(), 0.0);
            assert!((out.primitives[6].opacity() - 1.0).abs() < 0.01);
            assert!(
                !out.primitives
                    .iter()
                    .any(|p| p.prim_type() == PrimType::Image),
                "FollowDesktop + Backdrop=None must not emit desktop/blurred image primitives"
            );
        }
    }

    #[test]
    fn solid_color_mode_uses_custom_rgb_and_ignores_scrim_blur_and_backdrop_kind() {
        use unbound_asset::AssetId;
        use unbound_gpu::data::{PrimType, unpack_rgba8};
        use unbound_math::Vec2;
        use unbound_theme::BackdropPreference;

        use crate::image::{ImageAssetResolver, ResolvedImage};
        use crate::settings_preview_card::{
            PreviewBackdropVisual, render_settings_preview_card_with_assets,
        };

        struct StubResolver;
        impl ImageAssetResolver for StubResolver {
            fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
                Some(ResolvedImage {
                    layer: id.0,
                    uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                    size: Vec2::new(1920.0, 1080.0),
                    rotate_ccw90: false,
                })
            }
        }

        let rect = preview_rect();
        let custom_rgb = Color::from_srgb8(0x1F, 0x3A, 0x5F, 255);
        let base = render_settings_preview_card_with_assets(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_background_mode(BackgroundMode::SolidColor)
                .with_solid_color(custom_rgb)
                .with_backdrop_kind(BackdropPreference::None)
                .with_scrim_strength(0.0)
                .with_blur_strength(0.0)
                .with_backdrop_visual(PreviewBackdropVisual::StaticImage(AssetId(1)))
                .with_blurred_backdrop_asset(Some(AssetId(2))),
            rect,
            Some(&StubResolver),
            None,
            None,
        );
        let varied = render_settings_preview_card_with_assets(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_background_mode(BackgroundMode::SolidColor)
                .with_solid_color(custom_rgb)
                .with_backdrop_kind(BackdropPreference::Tabbed)
                .with_scrim_strength(0.95)
                .with_blur_strength(1.0)
                .with_backdrop_visual(PreviewBackdropVisual::StaticImage(AssetId(1)))
                .with_blurred_backdrop_asset(Some(AssetId(2))),
            rect,
            Some(&StubResolver),
            None,
            None,
        );
        let bg_payload = base.payloads[base.primitives[0].extra_payload_idx as usize];
        assert_eq!(unpack_rgba8(bg_payload.extra), [0x1F, 0x3A, 0x5F, 255]);
        assert!(
            !base
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image)
        );
        assert_eq!(base.primitives, varied.primitives);
        assert_eq!(base.payloads, varied.payloads);
    }

    #[test]
    fn custom_media_defaults_to_crisp_zero_blur_and_ignores_backdrop_kind() {
        use unbound_asset::{AssetId, VideoSurfaceHandle};
        use unbound_gpu::data::PrimType;
        use unbound_math::Vec2;
        use unbound_theme::BackdropPreference;

        use crate::image::{ImageAssetResolver, ResolvedImage};
        use crate::settings_preview_card::{
            PreviewBackdropVisual, render_settings_preview_card_with_assets,
        };

        struct StubResolver;
        impl ImageAssetResolver for StubResolver {
            fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
                Some(ResolvedImage {
                    layer: id.0,
                    uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                    size: Vec2::new(1920.0, 1080.0),
                    rotate_ccw90: false,
                })
            }
        }

        let rect = preview_rect();
        for mode in [BackgroundMode::Picture, BackgroundMode::Slideshow] {
            let crisp_mica = render_settings_preview_card_with_assets(
                &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                    .with_background_mode(mode)
                    .with_backdrop_kind(BackdropPreference::Mica)
                    .with_scrim_strength(0.4)
                    .with_backdrop_visual(PreviewBackdropVisual::StaticImage(AssetId(21)))
                    .with_blurred_backdrop_asset(Some(AssetId(22))),
                rect,
                Some(&StubResolver),
                None,
                None,
            );
            let crisp_images: Vec<_> = crisp_mica
                .primitives
                .iter()
                .filter(|p| p.prim_type() == PrimType::Image)
                .collect();
            assert_eq!(crisp_images.len(), 1);
            assert_eq!(crisp_images[0].border_token_or_tex, 21);

            for kind in [
                BackdropPreference::Tabbed,
                BackdropPreference::Acrylic,
                BackdropPreference::None,
            ] {
                let other = render_settings_preview_card_with_assets(
                    &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                        .with_background_mode(mode)
                        .with_backdrop_kind(kind)
                        .with_scrim_strength(0.4)
                        .with_backdrop_visual(PreviewBackdropVisual::StaticImage(AssetId(21)))
                        .with_blurred_backdrop_asset(Some(AssetId(22))),
                    rect,
                    Some(&StubResolver),
                    None,
                    None,
                );
                assert_eq!(crisp_mica.primitives, other.primitives);
                assert_eq!(crisp_mica.payloads, other.payloads);
            }
        }

        let video_img = ResolvedImage {
            layer: 51,
            uv: Rect::new(0.0, 0.0, 1.0, 1.0),
            size: Vec2::new(1280.0, 720.0),
            rotate_ccw90: false,
        };
        let video_blur = ResolvedImage {
            layer: 52,
            ..video_img
        };
        let video_crisp = render_settings_preview_card_with_assets(
            &SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_background_mode(BackgroundMode::Video)
                .with_backdrop_kind(BackdropPreference::Acrylic)
                .with_backdrop_visual(PreviewBackdropVisual::VideoSurface(VideoSurfaceHandle(9))),
            rect,
            None,
            Some(video_img),
            Some(video_blur),
        );
        let video_images: Vec<_> = video_crisp
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .collect();
        assert_eq!(video_images.len(), 1);
        assert_eq!(video_images[0].border_token_or_tex, 51);
    }

    #[test]
    fn tri_split_clip_nodes_keep_noop_sentinel_for_zero_and_f16_underflow() {
        let rect = Rect::new(12.0, 24.0, 240.0, 120.0);
        for zero_like in [0.0_f32, -2.0, 1.0e-9] {
            let slices = super::tri_split_clip_nodes(rect, zero_like);
            for slice in slices {
                assert_eq!(slice.radii_0, [0; 4]);
                assert_eq!(slice.rounded_clip_0, unbound_gpu::NOOP_ROUNDED_CLIP);
            }
        }
        let rounded_slices = super::tri_split_clip_nodes(rect, 8.0);
        for slice in rounded_slices {
            assert_ne!(slice.radii_0, [0; 4]);
            assert_eq!(slice.rounded_clip_0, rect.to_center_half());
        }
    }
}
