use accesskit::Role;
use unbound_a11y::{A11yNode, Semantics};
use unbound_gpu::data::{
    BlendMode, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform, PrimFlags, PrimType,
    SubElement,
};
use unbound_gpu::{Camera, SceneUpload};
use unbound_headless::{Frame, FrameBuilder, NodeKind};
use unbound_input::HitRegion;
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, GlyphQuad, ShapedText, TextEngine, TextStyle};
use unbound_theme::Token;

use crate::button::{self, ButtonDesc, ButtonVisualState};

#[derive(Copy, Clone, Debug)]
pub struct Palette {
    pub background: u16,
    pub surface: u16,
    pub border: u16,
    pub primary: u16,
    pub secondary: u16,
    pub success: u16,
    pub warning: u16,
    pub danger: u16,
    pub text: u16,
    pub text_muted: u16,
    pub shadow: u16,
    pub primary_hover: u16,
    pub primary_pressed: u16,
    pub on_primary: u16,
    pub focus_ring: u16,
    pub disabled_fill: u16,
    pub header_bg: u16,
    pub nav_bg: u16,
    pub nav_hover: u16,
    pub nav_selected: u16,
    pub card_bg: u16,
    pub card_border: u16,
    pub stage_bg: u16,
    pub stage_grid: u16,
    pub control_track: u16,
    pub control_thumb: u16,
    pub control_hover: u16,
    pub code_bg: u16,
    pub code_text: u16,
    pub overlay_scrim: u16,
    pub overlay_bg: u16,
    pub primary_soft: u16,
    pub success_soft: u16,
    pub warning_soft: u16,
    pub danger_soft: u16,
    pub hero_start: u16,
    pub hero_end: u16,
    pub on_hero: u16,
    pub selection_fill: u16,
    pub divider: u16,
    pub hud_bg: u16,
    pub hud_text: u16,
    pub accent_soft: u16,
    pub grid_dot: u16,
    pub secondary_soft: u16,
    pub nav_text: u16,
    pub nav_text_muted: u16,
    pub hero_scrim: u16,
}

impl Palette {
    #[must_use]
    pub fn swatches(&self) -> [(&'static str, u16); 12] {
        [
            ("Surface", self.surface),
            ("Raised", self.card_bg),
            ("Primary", self.primary),
            ("Primary soft", self.primary_soft),
            ("Accent", self.secondary),
            ("Success", self.success),
            ("Warning", self.warning),
            ("Danger", self.danger),
            ("Text", self.text),
            ("Muted", self.text_muted),
            ("Outline", self.border),
            ("Shadow", self.shadow),
        ]
    }
}

#[must_use]
pub const fn palette() -> Palette {
    Palette {
        background: Token::SURFACE.raw(),
        surface: Token::SURFACE_RAISED.raw(),
        border: Token::OUTLINE.raw(),
        primary: Token::PRIMARY.raw(),
        secondary: Token::SECONDARY.raw(),
        success: Token::SUCCESS.raw(),
        warning: Token::WARNING.raw(),
        danger: Token::ERROR.raw(),
        text: Token::TEXT_PRIMARY.raw(),
        text_muted: Token::TEXT_SECONDARY.raw(),
        shadow: Token::SHADOW.raw(),
        primary_hover: Token::PRIMARY_HOVER.raw(),
        primary_pressed: Token::PRIMARY_PRESSED.raw(),
        on_primary: Token::ON_PRIMARY.raw(),
        focus_ring: Token::FOCUS_RING.raw(),
        disabled_fill: Token::DISABLED.raw(),
        header_bg: Token::HEADER_BG.raw(),
        nav_bg: Token::NAV_BG.raw(),
        nav_hover: Token::NAV_HOVER.raw(),
        nav_selected: Token::NAV_SELECTED.raw(),
        card_bg: Token::CARD_BG.raw(),
        card_border: Token::CARD_BORDER.raw(),
        stage_bg: Token::CANVAS_BACKDROP.raw(),
        stage_grid: Token::GRID.raw(),
        control_track: Token::CONTROL_TRACK.raw(),
        control_thumb: Token::CONTROL_THUMB.raw(),
        control_hover: Token::CONTROL_HOVER.raw(),
        code_bg: Token::CODE_BG.raw(),
        code_text: Token::CODE_TEXT.raw(),
        overlay_scrim: Token::SCRIM.raw(),
        overlay_bg: Token::OVERLAY_BG.raw(),
        primary_soft: Token::PRIMARY_SOFT.raw(),
        success_soft: Token::SUCCESS_SOFT.raw(),
        warning_soft: Token::WARNING_SOFT.raw(),
        danger_soft: Token::ERROR_SOFT.raw(),
        hero_start: Token::HERO_START.raw(),
        hero_end: Token::HERO_END.raw(),
        on_hero: Token::ON_HERO.raw(),
        selection_fill: Token::SELECTION.raw(),
        divider: Token::DIVIDER.raw(),
        hud_bg: Token::HUD_BG.raw(),
        hud_text: Token::HUD_TEXT.raw(),
        accent_soft: Token::ACCENT_SOFT.raw(),
        grid_dot: Token::GRID_DOT.raw(),
        secondary_soft: Token::SECONDARY_SOFT.raw(),
        nav_text: Token::NAV_TEXT.raw(),
        nav_text_muted: Token::NAV_TEXT_MUTED.raw(),
        hero_scrim: Token::HERO_SCRIM.raw(),
    }
}

#[derive(Default)]
pub struct Gallery {
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub transforms: Vec<GpuTransform>,
    pub clips: Vec<GpuClipNode>,
    pub payloads: Vec<GpuPayload>,
    pub pending_icons: Vec<unbound_widgets::IconDrawCommand>,
    pub backdrops: Vec<unbound_widgets::BackdropRequest>,
    pub camera: Camera,
}

impl Gallery {
    pub(crate) fn new() -> Self {
        Self {
            primitives: Vec::new(),
            transforms: vec![GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            pending_icons: Vec::new(),
            backdrops: Vec::new(),
            camera: Camera::ui((1280.0, 720.0), 1.0),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill: u16,
        border: u16,
        border_width: f32,
        shadow: f32,
        z: u16,
    ) {
        let prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w, h],
            corner_radii: unbound_math::f16::pack_radii([radius; 4]),
            border_width: unbound_math::f16::f32_to_f16(border_width),
            shadow_blur: unbound_math::f16::f32_to_f16(shadow),
            transform_idx: 0,
            clip_idx: unbound_gpu::data::CLIP_NONE,
            fill_token_or_uv: u32::from(fill),
            border_token_or_tex: u32::from(border),
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                SubElement::Background as u16,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            extra_payload_idx: 0,
        };
        self.primitives.push(prim);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stroke(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: u16,
        z: u16,
    ) {
        let prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w, h],
            corner_radii: unbound_math::f16::pack_radii([radius; 4]),
            border_width: unbound_math::f16::f32_to_f16(2.0),
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: unbound_gpu::data::CLIP_NONE,
            fill_token_or_uv: 0,
            border_token_or_tex: u32::from(color),
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Stroke,
                BlendMode::Normal,
                SubElement::Border as u16,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            extra_payload_idx: 0,
        };
        self.primitives.push(prim);
    }

    pub(crate) fn glyph(&mut self, quad: &GlyphQuad, color: u16, z: u16) {
        let payload = GpuPayload {
            p0: [quad.uv[0], quad.uv[1]],
            p1: [quad.uv[2], quad.uv[3]],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        };
        let payload_idx = self.payloads.len() as u32;
        self.payloads.push(payload);

        let prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [quad.rect.origin.x, quad.rect.origin.y],
            size: [quad.rect.width(), quad.rect.height()],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: unbound_gpu::data::CLIP_NONE,
            fill_token_or_uv: u32::from(color),
            border_token_or_tex: quad.layer,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                if quad.color {
                    PrimType::GlyphColor
                } else {
                    PrimType::Glyph
                },
                BlendMode::Normal,
                SubElement::Content as u16 | if quad.msdf { PrimFlags::MSDF.bits() } else { 0 },
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            extra_payload_idx: payload_idx,
        };
        self.primitives.push(prim);
    }

    pub(crate) fn curve(
        &mut self,
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        line_width: f32,
        color: u16,
        z: u16,
    ) {
        let segment = unbound_vector::QuadSegment::new(
            Vec2::new(p0[0], p0[1]),
            Vec2::new(p1[0], p1[1]),
            Vec2::new(p2[0], p2[1]),
        );
        let instance = unbound_vector::CurveInstance::from_quad(&segment, line_width);
        let draw = unbound_gpu::CurveDraw::new([0, 0], &instance, u32::from(color), line_width, z);
        let mut prim = draw.primitive;
        prim.extra_payload_idx = self.payloads.len() as u32;
        prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::Curve,
            BlendMode::Normal,
            SubElement::Content as u16,
        );
        let transform_idx = if draw.transform == GpuTransform::IDENTITY {
            0
        } else {
            let idx = self.transforms.len() as u32;
            self.transforms.push(draw.transform);
            idx
        };
        prim.transform_idx = transform_idx;
        self.payloads.push(draw.payload);
        self.primitives.push(prim);
    }

    #[must_use]
    pub fn upload<'a>(
        &'a self,
        generation: u64,
        dirty_ranges: &'a [(u32, u32)],
    ) -> SceneUpload<'a> {
        SceneUpload {
            primitives: &self.primitives,
            transforms: &self.transforms,
            clips: &self.clips,
            payloads: &self.payloads,
            generation,
            camera: self.camera,
            key_prefix: (unbound_gpu::data::PassLayer::Ui as u64) << 56,
            dirty_ranges,
            aux_changed: false,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TextMetrics {
    pub width: f32,
    pub height: f32,
    pub ascent: f32,
    pub descent: f32,
    pub first_baseline: f32,
    pub line_count: u32,
}

impl TextMetrics {
    #[must_use]
    pub fn line_height(&self) -> f32 {
        self.ascent + self.descent
    }
}

pub struct Labels {
    pub cache: GlyphCache,
    pub icon_atlas: unbound_icons::IconAtlas,
    icon_frame: u64,
    pub engine: TextEngine,
    raster_scale: f32,
    prewarmed: Option<(f32, f32)>,
}

impl Labels {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: GlyphCache::new(),
            icon_atlas: unbound_icons::IconAtlas::new(),
            icon_frame: 0,
            engine: TextEngine::with_shared_font_db(unbound_text::global_shared_font_db()),
            raster_scale: 1.0,
            prewarmed: None,
        }
    }

    pub fn set_raster_scale(&mut self, scale: f32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self.raster_scale = scale.clamp(0.5, 4.0);
    }

    pub fn set_snap_phases(&mut self, snap: bool) {
        let mut settings = self.cache.settings().clone();
        settings.phase_mode = unbound_text::PhaseMode::from(snap);
        self.cache.apply_settings(&settings, None);
    }

    #[must_use]
    pub fn raster_scale(&self) -> f32 {
        self.raster_scale
    }

    pub fn begin_icon_frame(&mut self) {
        self.icon_frame = self.icon_frame.saturating_add(1);
        self.icon_atlas.begin_frame(self.icon_frame);
    }

    #[must_use]
    pub fn center_in_rect(metrics: &TextMetrics, rect: Rect) -> Vec2 {
        let x = rect.origin.x + (rect.size.x - metrics.width) * 0.5;
        let middle = (metrics.ascent - metrics.descent) * 0.5;
        let target_baseline = rect.origin.y + rect.size.y * 0.5 + middle;
        Vec2::new(x, target_baseline - metrics.first_baseline)
    }

    pub fn metrics(&mut self, text: &str, size: f32) -> TextMetrics {
        let scale = self.raster_scale;
        let shaped = self.engine.shape(text, &TextStyle::sized(size * scale));
        metrics_of(&shaped, scale)
    }

    pub fn prewarm(&mut self, text: &str, size: f32) {
        let scale = self.raster_scale;
        if self.prewarmed == Some((size, scale)) {
            return;
        }
        let style = TextStyle::sized(size * scale);
        let shaped = self.engine.shape(text, &style);
        let _ = self
            .cache
            .quads_for(&mut self.engine, &shaped, Vec2::ZERO, 400, false);
        self.prewarmed = Some((size, scale));
    }

    pub fn layout(&mut self, text: &str, origin: Vec2, size: f32) -> Vec<GlyphQuad> {
        self.layout_measured(text, origin, size).0
    }

    pub fn layout_measured(
        &mut self,
        text: &str,
        origin: Vec2,
        size: f32,
    ) -> (Vec<GlyphQuad>, TextMetrics) {
        let scale = self.raster_scale;
        let style = TextStyle::sized(size * scale);
        let shaped = self.engine.shape(text, &style);
        let metrics = metrics_of(&shaped, scale);
        let mut quads = self
            .cache
            .quads_for(&mut self.engine, &shaped, origin * scale, 400, false);
        if (scale - 1.0).abs() > 1e-6 {
            for quad in &mut quads {
                quad.rect.origin.x /= scale;
                quad.rect.origin.y /= scale;
                quad.rect.size.x /= scale;
                quad.rect.size.y /= scale;
            }
        }
        (quads, metrics)
    }

    #[must_use]
    pub fn measure(&mut self, text: &str, size: f32) -> Vec2 {
        let scale = self.raster_scale;
        self.engine.measure(text, &TextStyle::sized(size * scale)) / scale
    }

    pub fn layout_wrapped(
        &mut self,
        text: &str,
        origin: Vec2,
        size: f32,
        max_width: f32,
    ) -> Vec<GlyphQuad> {
        let scale = self.raster_scale;
        let style = TextStyle::sized(size * scale);
        let shaped = self
            .engine
            .shape_wrapped(text, &style, (max_width * scale).max(1.0));
        let mut quads = self
            .cache
            .quads_for(&mut self.engine, &shaped, origin * scale, 400, false);
        if (scale - 1.0).abs() > 1e-6 {
            for quad in &mut quads {
                quad.rect.origin.x /= scale;
                quad.rect.origin.y /= scale;
                quad.rect.size.x /= scale;
                quad.rect.size.y /= scale;
            }
        }
        quads
    }

    pub fn layout_styled(&mut self, text: &str, origin: Vec2, style: &TextStyle) -> Vec<GlyphQuad> {
        self.layout_styled_measured(text, origin, style).0
    }

    pub fn layout_styled_measured(
        &mut self,
        text: &str,
        origin: Vec2,
        style: &TextStyle,
    ) -> (Vec<GlyphQuad>, TextMetrics) {
        let scale = self.raster_scale;
        let mut style = style.clone();
        style.font_size *= scale;
        let shaped = self.engine.shape(text, &style);
        let metrics = metrics_of(&shaped, scale);
        let mut quads = self.cache.quads_for(
            &mut self.engine,
            &shaped,
            origin * scale,
            style.weight,
            style.italic,
        );
        if (scale - 1.0).abs() > 1e-6 {
            for quad in &mut quads {
                quad.rect.origin.x /= scale;
                quad.rect.origin.y /= scale;
                quad.rect.size.x /= scale;
                quad.rect.size.y /= scale;
            }
        }
        (quads, metrics)
    }

    #[must_use]
    pub fn measure_styled(&mut self, text: &str, style: &TextStyle) -> Vec2 {
        let scale = self.raster_scale;
        let mut style = style.clone();
        style.font_size *= scale;
        self.engine.measure(text, &style) / scale
    }

    pub fn metrics_styled(&mut self, text: &str, style: &TextStyle) -> TextMetrics {
        let scale = self.raster_scale;
        let mut style = style.clone();
        style.font_size *= scale;
        let shaped = self.engine.shape(text, &style);
        metrics_of(&shaped, scale)
    }

    pub fn resolved_families(&mut self, text: &str, style: &TextStyle) -> Vec<String> {
        let scale = self.raster_scale;
        let mut style = style.clone();
        style.font_size *= scale;
        self.engine.resolved_families(text, &style)
    }
}

fn metrics_of(shaped: &ShapedText, scale: f32) -> TextMetrics {
    TextMetrics {
        width: shaped.width / scale,
        height: shaped.height / scale,
        ascent: shaped.ascent / scale,
        descent: shaped.descent / scale,
        first_baseline: shaped.first_baseline / scale,
        line_count: shaped.line_count,
    }
}

impl Default for Labels {
    fn default() -> Self {
        Self::new()
    }
}

#[must_use]
pub fn button_rect() -> Rect {
    Rect::new(120.0, 468.0, 200.0, 44.0)
}

pub const DEFAULT_BUTTON_NODE: u64 = 2;

const A11Y_ROOT: u64 = 1;

const BUTTON_LABEL_ALPHABET: &str = "Clicked: 0123456789";

pub fn build(
    labels: &mut Labels,
    palette: &Palette,
    viewport: (f32, f32),
) -> (Gallery, Vec<GlyphQuad>) {
    let button = ButtonDesc::new(button_rect(), "Clicked: 0");
    let (scene, glyphs, _, _) = build_interactive(
        labels,
        palette,
        viewport,
        &button,
        DEFAULT_BUTTON_NODE,
        ButtonVisualState::default(),
        0,
    );
    (scene, glyphs)
}

pub fn build_interactive(
    labels: &mut Labels,
    palette: &Palette,
    viewport: (f32, f32),
    button: &ButtonDesc,
    node: u64,
    visual: ButtonVisualState,
    click_count: u32,
) -> (Gallery, Vec<GlyphQuad>, Vec<HitRegion>, Semantics) {
    let mut scene = Gallery::new();
    scene.camera = Camera::ui(viewport, 1.0);

    let at = |x: f32, y: f32| (x, y);

    let (bx, by) = at(0.0, 0.0);
    scene.rect(
        bx,
        by,
        viewport.0,
        viewport.1,
        0.0,
        palette.background,
        palette.background,
        0.0,
        0.0,
        0,
    );

    let title = labels.layout(
        "Unbound UI — component gallery",
        Vec2::new(at(40.0, 32.0).0, at(40.0, 32.0).1),
        28.0,
    );
    for quad in &title {
        scene.glyph(quad, palette.text, 100);
    }

    let swatches = [
        ("Primary", palette.primary),
        ("Secondary", palette.secondary),
        ("Success", palette.success),
        ("Warning", palette.warning),
        ("Danger", palette.danger),
    ];

    for (index, (name, token)) in swatches.iter().enumerate() {
        let x = 40.0 + index as f32 * 150.0;
        let z = 200 + index as u16;
        let (rx, ry) = at(x, 100.0);
        scene.rect(
            rx,
            ry,
            120.0,
            64.0,
            12.0,
            *token,
            palette.border,
            1.0,
            14.0,
            z + 1,
        );
        let label = labels.layout(
            name,
            Vec2::new(at(x + 10.0, 174.0).0, at(x + 10.0, 174.0).1),
            13.0,
        );
        for quad in &label {
            scene.glyph(quad, palette.text_muted, z + 2);
        }
    }

    let (cx, cy) = at(40.0, 230.0);
    scene.rect(
        cx,
        cy,
        360.0,
        150.0,
        16.0,
        palette.surface,
        palette.border,
        1.0,
        18.0,
        301,
    );
    let card_title = labels.layout(
        "Card / radius + border + analytic shadow",
        Vec2::new(at(60.0, 250.0).0, at(60.0, 250.0).1),
        16.0,
    );
    for quad in &card_title {
        scene.glyph(quad, palette.text, 302);
    }
    let card_body = labels.layout(
        "Analytic shadow (erf), zero offscreen passes.",
        Vec2::new(at(60.0, 278.0).0, at(60.0, 278.0).1),
        13.0,
    );
    for quad in &card_body {
        scene.glyph(quad, palette.text_muted, 302);
    }

    let (sx, sy) = at(430.0, 230.0);
    scene.rect(
        sx,
        sy,
        160.0,
        150.0,
        16.0,
        palette.surface,
        palette.surface,
        0.0,
        0.0,
        400,
    );
    scene.stroke(sx, sy, 160.0, 150.0, 16.0, palette.primary, 401);
    let stroke_label = labels.layout(
        "Stroke / focus ring",
        Vec2::new(at(sx + 12.0, sy + 120.0).0, at(sx + 12.0, sy + 120.0).1),
        13.0,
    );
    for quad in &stroke_label {
        scene.glyph(quad, palette.text_muted, 402);
    }

    let (gx, gy) = at(620.0, 230.0);
    scene.rect(
        gx,
        gy,
        300.0,
        150.0,
        16.0,
        palette.surface,
        palette.border,
        1.0,
        0.0,
        500,
    );
    for (index, color) in [palette.primary, palette.secondary, palette.success]
        .iter()
        .enumerate()
    {
        let f = index as f32;
        scene.curve(
            [gx + 20.0, gy + 30.0 + f * 30.0],
            [gx + 150.0, gy + 110.0 - f * 20.0],
            [gx + 280.0, gy + 30.0 + f * 30.0],
            3.0,
            *color,
            501 + index as u16,
        );
    }
    let curve_label = labels.layout(
        "Curves / quadratic Bezier analytic SDF",
        Vec2::new(at(gx + 14.0, gy + 120.0).0, at(gx + 14.0, gy + 120.0).1),
        13.0,
    );
    for quad in &curve_label {
        scene.glyph(quad, palette.text_muted, 505);
    }

    scene.rect(
        40.0,
        410.0,
        360.0,
        150.0,
        16.0,
        palette.surface,
        palette.border,
        1.0,
        18.0,
        700,
    );
    let interactive_title = labels.layout(
        "Button / the first interactive widget",
        Vec2::new(60.0, 430.0),
        16.0,
    );
    for quad in &interactive_title {
        scene.glyph(quad, palette.text, 701);
    }
    labels.prewarm(BUTTON_LABEL_ALPHABET, button.font_size);
    let mut glyphs = labels.layout(&button.label, Vec2::ZERO, button.font_size);
    let artifacts = button::emit_button(node, button, visual, &mut glyphs);
    let base = scene.payloads.len() as u32;
    let mut primitives = artifacts.primitives;
    for prim in &mut primitives {
        if matches!(prim.prim_type(), PrimType::Glyph | PrimType::GlyphColor) {
            prim.extra_payload_idx += base;
        }
    }
    scene.primitives.extend(primitives);
    scene.payloads.extend(artifacts.payloads);
    if let Some(spec) = artifacts.focus_visual {
        let [inner, outer] = unbound_widgets::build_focus_adorner_primitives(
            spec,
            709,
            710,
            unbound_gpu::data::CLIP_NONE,
            1.0,
        );
        if spec.double_layer {
            scene.primitives.push(inner);
        }
        scene.primitives.push(outer);
    }
    let button_hint = labels.layout(
        "hover / press / click · Tab to focus · Space to activate",
        Vec2::new(60.0, 524.0),
        13.0,
    );
    for quad in &button_hint {
        scene.glyph(quad, palette.text_muted, 701);
    }

    let hint = labels.layout(
        "T / cycle theme    Space / theme    wheel / zoom    drag / pan",
        Vec2::new(at(40.0, viewport.1 - 60.0).0, at(40.0, viewport.1 - 60.0).1),
        14.0,
    );
    for quad in &hint {
        scene.glyph(quad, palette.text_muted, 600);
    }

    let mut semantics = Semantics::new(A11Y_ROOT);
    semantics.upsert(
        A11Y_ROOT,
        A11yNode::new(
            Role::Window,
            "Unbound UI — component gallery",
            Rect::new(0.0, 0.0, viewport.0, viewport.1),
        ),
    );
    let mut button_node = artifacts.a11y.unwrap_or_default();
    button_node.value = click_count.to_string();
    semantics.upsert(node, button_node);
    semantics.set_children(A11Y_ROOT, &[node]);

    (
        scene,
        glyphs,
        artifacts.hit.into_iter().collect(),
        semantics,
    )
}

#[must_use]
pub fn button_frame(viewport: (f32, f32), button: &ButtonDesc, glyphs: &[GlyphQuad]) -> Frame {
    let viewport = Rect::new(0.0, 0.0, viewport.0, viewport.1);
    let mut frame = FrameBuilder::new(viewport);
    frame.open(NodeKind::Container, viewport, "Root");
    frame.open(
        NodeKind::Container,
        Rect::new(40.0, 410.0, 360.0, 150.0),
        "ButtonCard",
    );
    frame.open(
        NodeKind::Interactive {
            min_size: NodeKind::DEFAULT_MIN_SIZE,
            occluded: false,
        },
        button.rect,
        "Button",
    );
    frame.set_clip(button.rect);
    if let Some(ink) = button::ink_bounds(glyphs) {
        frame.open(
            NodeKind::Text {
                ink,
                ellipsis: false,
            },
            ink,
            "Label",
        );
        frame.close();
    }
    frame.close();
    frame.close();
    frame.close();
    frame.build()
}

#[must_use]
pub fn scene_bounds(scene: &Gallery) -> Rect {
    let mut bounds = Rect::ZERO;
    for prim in &scene.primitives {
        let rect = Rect::new(
            prim.local_pos[0],
            prim.local_pos[1],
            prim.size[0],
            prim.size[1],
        );
        bounds = bounds.union(&rect);
    }
    bounds
}
