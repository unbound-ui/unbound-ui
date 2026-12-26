use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
    pack_rgba8,
};
use unbound_math::{Rect, Vec2, f16};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::{CornerContext, OutlineMetrics, ThemeState, Token};
use unbound_vector::cubic_to_quads;

#[allow(clippy::too_many_arguments)]
pub fn instance(
    rect: Rect,
    radii: [f32; 4],
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    kind: PrimType,
    sub: SubElement,
    z: u16,
) -> GpuPrimitiveInstance {
    let effective_border_width = if kind == PrimType::RoundedRect && border == Token::NONE {
        0.0
    } else {
        border_width
    };
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [rect.origin.x, rect.origin.y],
        size: [rect.size.x, rect.size.y],
        corner_radii: f16::pack_radii(radii),
        border_width: f16::f32_to_f16(effective_border_width),
        shadow_blur: f16::f32_to_f16(shadow),
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(fill.raw()),
        border_token_or_tex: u32::from(border.raw()),
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(kind, BlendMode::Normal, sub as u16),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        extra_payload_idx: 0,
    }
}

pub fn surface(rect: Rect, radius: f32, fill: Token, z: u16) -> GpuPrimitiveInstance {
    surface_radii(rect, [radius; 4], fill, z)
}

pub fn surface_radii(rect: Rect, radii: [f32; 4], fill: Token, z: u16) -> GpuPrimitiveInstance {
    instance(
        rect,
        radii,
        fill,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    )
}

pub fn surface_colored(rect: Rect, radius: f32, fill: SpanColor, z: u16) -> GpuPrimitiveInstance {
    match fill {
        SpanColor::Token(token) => surface(rect, radius, token, z),
        SpanColor::Rgba(rgba) => {
            let mut prim = surface(rect, radius, Token::NONE, z);
            prim.fill_token_or_uv = pack_rgba8(rgba);
            prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
            prim
        }
    }
}

pub fn concave_corner(
    rect: Rect,
    circle_center: [f32; 2],
    radius: f32,
    fill: Token,
    z: u16,
) -> GpuPrimitiveInstance {
    instance(
        rect,
        [circle_center[0], circle_center[1], radius, 0.0],
        fill,
        Token::NONE,
        0.0,
        0.0,
        PrimType::ConcaveCorner,
        SubElement::Background,
        z,
    )
}

pub fn concave_corner_with_opacity(
    rect: Rect,
    circle_center: [f32; 2],
    radius: f32,
    fill: Token,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let mut prim = concave_corner(rect, circle_center, radius, fill, z);
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    prim
}

pub fn concave_corner_with_curve(
    rect: Rect,
    circle_center: [f32; 2],
    radius: f32,
    fill: Token,
    opacity: f32,
    corner_n: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    concave_corner_with_opacity(rect, circle_center, radius, fill, opacity, z)
        .with_corner_n(corner_n)
}

pub fn surface_exempt(rect: Rect, radius: f32, fill: Token, z: u16) -> GpuPrimitiveInstance {
    surface(rect, radius, fill, z).with_corner_exempt()
}

pub fn outlined_exempt(
    rect: Rect,
    radius: f32,
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outlined(rect, radius, fill, border, border_width, shadow, z).with_corner_exempt()
}

pub fn circle(rect: Rect, fill: Token, z: u16) -> GpuPrimitiveInstance {
    surface_exempt(rect, rect.size.x.min(rect.size.y) * 0.5, fill, z)
}

pub fn outlined(
    rect: Rect,
    radius: f32,
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outlined_radii(rect, [radius; 4], fill, border, border_width, shadow, z)
}

pub fn outlined_radii(
    rect: Rect,
    radii: [f32; 4],
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    instance(
        rect,
        radii,
        fill,
        border,
        border_width,
        shadow,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    )
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum OutlineWidthRole {
    #[default]
    Primary,
    LightFocus,
    Scaled(f32),
}

impl OutlineWidthRole {
    #[must_use]
    pub fn resolve_width(self, metrics: OutlineMetrics) -> f32 {
        match self {
            Self::Primary => metrics.selection_outline_width.max(0.0),
            Self::LightFocus => metrics.light_focus_outline_width.max(0.0),
            Self::Scaled(ratio) => {
                if ratio.is_finite() {
                    (metrics.selection_outline_width * ratio.max(0.0)).max(0.0)
                } else {
                    metrics.selection_outline_width.max(0.0)
                }
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct OutsetOutlineSpec {
    pub prim_index: usize,
    pub inner_rect: Rect,
    pub inner_radii: [f32; 4],
    pub role: OutlineWidthRole,
    pub extra_offset: f32,
    pub inner_prim_index: Option<usize>,
}

impl OutsetOutlineSpec {
    #[must_use]
    pub const fn uniform(
        prim_index: usize,
        inner_rect: Rect,
        inner_radius: f32,
        role: OutlineWidthRole,
    ) -> Self {
        Self {
            prim_index,
            inner_rect,
            inner_radii: [inner_radius; 4],
            role,
            extra_offset: 0.0,
            inner_prim_index: None,
        }
    }

    #[must_use]
    pub const fn with_radii(
        prim_index: usize,
        inner_rect: Rect,
        inner_radii: [f32; 4],
        role: OutlineWidthRole,
    ) -> Self {
        Self {
            prim_index,
            inner_rect,
            inner_radii,
            role,
            extra_offset: 0.0,
            inner_prim_index: None,
        }
    }

    #[must_use]
    pub const fn with_extra_offset(mut self, extra_offset: f32) -> Self {
        self.extra_offset = extra_offset;
        self
    }

    #[must_use]
    pub const fn with_inner_prim_index(mut self, inner_prim_index: usize) -> Self {
        self.inner_prim_index = Some(inner_prim_index);
        self
    }
}

#[must_use]
pub fn concentric_outset_radius(
    inner_radius: f32,
    outset_distance: f32,
    corner: CornerContext,
) -> f32 {
    if corner.settings.is_sharp() || !inner_radius.is_finite() || inner_radius <= 0.0 {
        return 0.0;
    }
    let delta = if outset_distance.is_finite() {
        outset_distance.max(0.0)
    } else {
        0.0
    };
    (inner_radius + delta).max(0.0)
}

#[must_use]
pub fn concentric_outset_radii(
    inner_radii: [f32; 4],
    outset_distance: f32,
    corner: CornerContext,
) -> [f32; 4] {
    inner_radii.map(|r| concentric_outset_radius(r, outset_distance, corner))
}

#[must_use]
pub fn resolve_concentric_outset_radii(
    base_inner_radii: [f32; 4],
    outset_distance: f32,
    corner: CornerContext,
) -> ([f32; 4], f32) {
    let effective_n = corner.settings.effective_n();
    if corner.settings.is_sharp() {
        return ([0.0; 4], effective_n);
    }
    let scaled_inner = corner.apply_to_radii(base_inner_radii, false);
    let outer = concentric_outset_radii(scaled_inner, outset_distance, corner);
    (outer, effective_n)
}

#[must_use]
pub fn resolve_concentric_outset_radius(
    base_inner_radius: f32,
    outset_distance: f32,
    corner: CornerContext,
) -> (f32, f32) {
    let ([r, _, _, _], n) =
        resolve_concentric_outset_radii([base_inner_radius; 4], outset_distance, corner);
    (r, n)
}

#[inline]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

struct ResolvedOutsetOutlineGeometry {
    expanded: Rect,
    outer_radii: [f32; 4],
    eff_width: f32,
    effective_n: f32,
}

#[inline]
fn resolve_outset_outline_geometry(
    inner_rect: Rect,
    inner_radii: [f32; 4],
    role: OutlineWidthRole,
    metrics: OutlineMetrics,
    corner: CornerContext,
    extra_offset: f32,
) -> ResolvedOutsetOutlineGeometry {
    let eff_width = role.resolve_width(metrics);
    let eff_offset =
        sanitize_non_negative(metrics.outset_gap) + sanitize_non_negative(extra_offset);
    let expand = eff_offset + eff_width;
    let expanded = Rect::new(
        inner_rect.origin.x - expand,
        inner_rect.origin.y - expand,
        (inner_rect.size.x + expand * 2.0).max(0.0),
        (inner_rect.size.y + expand * 2.0).max(0.0),
    );
    let (outer_radii, effective_n) = resolve_concentric_outset_radii(inner_radii, expand, corner);
    ResolvedOutsetOutlineGeometry {
        expanded,
        outer_radii,
        eff_width,
        effective_n,
    }
}

#[inline]
fn write_outset_outline_prim(prim: &mut GpuPrimitiveInstance, geom: ResolvedOutsetOutlineGeometry) {
    prim.local_pos = [geom.expanded.origin.x, geom.expanded.origin.y];
    prim.size = [geom.expanded.size.x, geom.expanded.size.y];
    prim.corner_radii = f16::pack_radii(geom.outer_radii);
    prim.border_width = f16::f32_to_f16(geom.eff_width);
    prim.set_corner_n(geom.effective_n);
    if geom.eff_width <= 0.0 || prim.border_token_or_tex == u32::from(Token::NONE.raw()) {
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), 0.0);
    }
}

pub fn apply_outset_outline_spec(
    prim: &mut GpuPrimitiveInstance,
    spec: OutsetOutlineSpec,
    metrics: OutlineMetrics,
    corner: CornerContext,
) {
    let geom = resolve_outset_outline_geometry(
        spec.inner_rect,
        spec.inner_radii,
        spec.role,
        metrics,
        corner,
        spec.extra_offset,
    );
    write_outset_outline_prim(prim, geom);
}

pub fn apply_outset_outline_spec_resolved(
    prim: &mut GpuPrimitiveInstance,
    spec: OutsetOutlineSpec,
    resolved_inner_radii: [f32; 4],
    metrics: OutlineMetrics,
    corner: CornerContext,
) {
    let eff_width = spec.role.resolve_width(metrics);
    let eff_offset =
        sanitize_non_negative(metrics.outset_gap) + sanitize_non_negative(spec.extra_offset);
    let expand = eff_offset + eff_width;
    let expanded = Rect::new(
        spec.inner_rect.origin.x - expand,
        spec.inner_rect.origin.y - expand,
        (spec.inner_rect.size.x + expand * 2.0).max(0.0),
        (spec.inner_rect.size.y + expand * 2.0).max(0.0),
    );
    let outer_radii = concentric_outset_radii(resolved_inner_radii, expand, corner);
    let effective_n = corner.settings.effective_n();
    write_outset_outline_prim(
        prim,
        ResolvedOutsetOutlineGeometry {
            expanded,
            outer_radii,
            eff_width,
            effective_n,
        },
    );
}

#[must_use]
pub fn outset_outline_radii(
    rect: Rect,
    radii: [f32; 4],
    border: Token,
    width: f32,
    offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let eff_width = sanitize_non_negative(width);
    let eff_offset = sanitize_non_negative(offset);
    let expand = eff_offset + eff_width;
    let expanded = Rect::new(
        rect.origin.x - expand,
        rect.origin.y - expand,
        (rect.size.x + expand * 2.0).max(0.0),
        (rect.size.y + expand * 2.0).max(0.0),
    );
    let outer_radii = concentric_outset_radii(radii, expand, CornerContext::default());
    let mut prim = instance(
        expanded,
        outer_radii,
        Token::NONE,
        border,
        eff_width,
        0.0,
        PrimType::Stroke,
        SubElement::Border,
        z,
    );
    let effective_opacity = if border == Token::NONE || eff_width <= 0.0 {
        0.0
    } else {
        opacity.clamp(0.0, 1.0)
    };
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, effective_opacity);
    prim
}

#[must_use]
pub fn outset_outline(
    rect: Rect,
    radius: f32,
    border: Token,
    width: f32,
    offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outset_outline_radii(rect, [radius; 4], border, width, offset, opacity, z)
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn outset_outline_radii_with_metrics(
    rect: Rect,
    base_radii: [f32; 4],
    border: Token,
    role: OutlineWidthRole,
    metrics: OutlineMetrics,
    corner: CornerContext,
    extra_offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let geom =
        resolve_outset_outline_geometry(rect, base_radii, role, metrics, corner, extra_offset);
    let mut prim = instance(
        geom.expanded,
        geom.outer_radii,
        Token::NONE,
        border,
        geom.eff_width,
        0.0,
        PrimType::Stroke,
        SubElement::Border,
        z,
    );
    prim.set_corner_n(geom.effective_n);
    let effective_opacity = if border == Token::NONE || geom.eff_width <= 0.0 {
        0.0
    } else {
        opacity.clamp(0.0, 1.0)
    };
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, effective_opacity);
    prim
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn outset_outline_with_metrics(
    rect: Rect,
    base_radius: f32,
    border: Token,
    role: OutlineWidthRole,
    metrics: OutlineMetrics,
    corner: CornerContext,
    extra_offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outset_outline_radii_with_metrics(
        rect,
        [base_radius; 4],
        border,
        role,
        metrics,
        corner,
        extra_offset,
        opacity,
        z,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn outset_outline_radii_from_theme(
    rect: Rect,
    base_radii: [f32; 4],
    border: Token,
    role: OutlineWidthRole,
    theme: &ThemeState,
    corner: CornerContext,
    extra_offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outset_outline_radii_with_metrics(
        rect,
        base_radii,
        border,
        role,
        theme.outline_metrics(),
        corner,
        extra_offset,
        opacity,
        z,
    )
}

#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn outset_outline_from_theme(
    rect: Rect,
    base_radius: f32,
    border: Token,
    role: OutlineWidthRole,
    theme: &ThemeState,
    corner: CornerContext,
    extra_offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outset_outline_radii_from_theme(
        rect,
        [base_radius; 4],
        border,
        role,
        theme,
        corner,
        extra_offset,
        opacity,
        z,
    )
}

pub fn glyphs(
    quads: &[GlyphQuad],
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    glyphs_with_opacity(quads, color, 1.0, z, primitives, payloads);
}

pub fn glyphs_with_opacity(
    quads: &[GlyphQuad],
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let clamped_opacity = opacity.clamp(0.0, 1.0);
    for quad in quads {
        let payload_idx = payloads.len() as u32;
        payloads.push(GpuPayload {
            p0: [quad.uv[0], quad.uv[1]],
            p1: [quad.uv[2], quad.uv[3]],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        });
        let mut glyph = instance(
            quad.rect,
            [0.0; 4],
            color,
            Token::NONE,
            0.0,
            0.0,
            if quad.color {
                PrimType::GlyphColor
            } else {
                PrimType::Glyph
            },
            SubElement::Content,
            z,
        );
        glyph.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
        glyph.border_token_or_tex = quad.layer;
        glyph.extra_payload_idx = payload_idx;
        if quad.msdf {
            glyph.prim_type_and_flags |= u32::from(PrimFlags::MSDF.bits()) << 16;
        }
        primitives.push(glyph);
    }
}

pub fn glyphs_colored(
    quads: &[GlyphQuad],
    color: SpanColor,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    match color {
        SpanColor::Token(token) => {
            glyphs_with_opacity(quads, token, opacity, z, primitives, payloads);
        }
        SpanColor::Rgba(rgba) => {
            let start = primitives.len();
            glyphs_with_opacity(quads, Token::NONE, opacity, z, primitives, payloads);
            let packed = pack_rgba8(rgba);
            let flag = u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
            for prim in &mut primitives[start..] {
                prim.fill_token_or_uv = packed;
                prim.prim_type_and_flags |= flag;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn curve_stroke(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (thickness * 0.5 + 1.5).ceil();
    let origin_x = start[0].min(end[0]) - pad;
    let origin_y = start[1].min(end[1]) - pad;
    let w = (start[0] - end[0]).abs() + pad * 2.0;
    let h = (start[1] - end[1]).abs() + pad * 2.0;
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(
        [start[0] - origin_x, start[1] - origin_y],
        [
            (start[0] + end[0]) * 0.5 - origin_x,
            (start[1] + end[1]) * 0.5 - origin_y,
        ],
        [end[0] - origin_x, end[1] - origin_y],
        thickness,
    ));
    let mut prim = instance(
        Rect::new(origin_x, origin_y, w, h),
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    prim.extra_payload_idx = payload_idx;
    primitives.push(prim);
}

#[allow(clippy::too_many_arguments)]
pub fn chevron_strokes_shared_bbox(
    a: [f32; 2],
    apex: [f32; 2],
    b: [f32; 2],
    thickness: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (thickness * 0.5 + 1.5).ceil();
    let min_x = a[0].min(apex[0]).min(b[0]) - pad;
    let min_y = a[1].min(apex[1]).min(b[1]) - pad;
    let max_x = a[0].max(apex[0]).max(b[0]) + pad;
    let max_y = a[1].max(apex[1]).max(b[1]) + pad;
    let rect = Rect::new(min_x, min_y, max_x - min_x, max_y - min_y);

    for (start, end) in [(a, apex), (apex, b)] {
        let payload_idx = payloads.len() as u32;
        payloads.push(GpuPayload::curve(
            [start[0] - min_x, start[1] - min_y],
            [
                (start[0] + end[0]) * 0.5 - min_x,
                (start[1] + end[1]) * 0.5 - min_y,
            ],
            [end[0] - min_x, end[1] - min_y],
            thickness,
        ));
        let mut prim = instance(
            rect,
            [0.0; 4],
            color,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Curve,
            SubElement::Content,
            z,
        );
        prim.extra_payload_idx = payload_idx;
        primitives.push(prim);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn chevron_down_strokes(
    center: Vec2,
    half_width: f32,
    half_height: f32,
    thickness: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let cx = center.x.round();
    let cy = center.y.round();
    let hw = half_width.max(1.0);
    let hh = half_height.max(1.0);
    let left = [cx - hw, cy - hh];
    let apex = [cx, cy + hh];
    let right = [cx + hw, cy - hh];
    chevron_strokes_shared_bbox(left, apex, right, thickness, color, z, primitives, payloads);
}

#[allow(clippy::too_many_arguments)]
pub fn arc_stroke(
    center: [f32; 2],
    radius: f32,
    start_angle: f32,
    sweep_angle: f32,
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (thickness * 0.5 + 1.5).ceil();
    let half = radius + pad;
    let origin_x = center[0] - half;
    let origin_y = center[1] - half;
    let size = half * 2.0;
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::arc(
        [half, half],
        radius,
        start_angle,
        sweep_angle,
        thickness,
    ));
    let mut prim = instance(
        Rect::new(origin_x, origin_y, size, size),
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Arc,
        SubElement::Content,
        z,
    );
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    primitives.push(prim);
}

#[allow(clippy::too_many_arguments)]
pub fn gradient_surface(
    rect: Rect,
    radius: f32,
    from_uv: [f32; 2],
    to_uv: [f32; 2],
    token_start: Token,
    token_end: Token,
    border: Token,
    border_width: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::gradient_linear(
        from_uv,
        to_uv,
        u32::from(token_start.raw()),
        u32::from(token_end.raw()),
        1.0,
    ));
    let mut prim = outlined(rect, radius, token_start, border, border_width, 0.0, z);
    prim.prim_type_and_flags |= u32::from(PrimFlags::GRADIENT_LINEAR.bits()) << 16;
    prim.extra_payload_idx = payload_idx;
    primitives.push(prim);
}

#[allow(clippy::too_many_arguments)]
pub fn quad_bezier_stroke(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if thickness <= 0.0 {
        return;
    }
    let pad = (thickness * 0.5 + 1.5).ceil();
    let min_x = p0[0].min(p1[0]).min(p2[0]) - pad;
    let min_y = p0[1].min(p1[1]).min(p2[1]) - pad;
    let max_x = p0[0].max(p1[0]).max(p2[0]) + pad;
    let max_y = p0[1].max(p1[1]).max(p2[1]) + pad;
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(
        [p0[0] - min_x, p0[1] - min_y],
        [p1[0] - min_x, p1[1] - min_y],
        [p2[0] - min_x, p2[1] - min_y],
        thickness,
    ));
    let mut prim = instance(
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(1.0),
            (max_y - min_y).max(1.0),
        ),
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(prim);
}

#[allow(clippy::too_many_arguments)]
pub fn cubic_bezier_stroke(
    p0: Vec2,
    p1: Vec2,
    p2: Vec2,
    p3: Vec2,
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if thickness <= 0.0 || opacity <= 0.0 {
        return;
    }
    for quad in cubic_to_quads(p0, p1, p2, p3, 0.25) {
        quad_bezier_stroke(
            [quad.p0.x, quad.p0.y],
            [quad.p1.x, quad.p1.y],
            [quad.p2.x, quad.p2.y],
            thickness,
            color,
            opacity,
            z,
            primitives,
            payloads,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn polyline_stroke(
    points: &[[f32; 2]],
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if points.len() < 2 || thickness <= 0.0 || opacity <= 0.0 {
        return;
    }
    for seg in points.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        quad_bezier_stroke(
            a, mid, b, thickness, color, opacity, z, primitives, payloads,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn dashed_line_stroke(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    dash_len: f32,
    gap_len: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if thickness <= 0.0 || opacity <= 0.0 {
        return;
    }
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let total_len = dx.hypot(dy);
    if total_len <= 1e-4 {
        return;
    }
    let dash = dash_len.max(1.0);
    let gap = gap_len.max(0.0);
    let period = dash + gap;
    let ux = dx / total_len;
    let uy = dy / total_len;
    let mut dist = 0.0;
    while dist < total_len {
        let seg_end = (dist + dash).min(total_len);
        let a = [start[0] + ux * dist, start[1] + uy * dist];
        let b = [start[0] + ux * seg_end, start[1] + uy * seg_end];
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        quad_bezier_stroke(
            a, mid, b, thickness, color, opacity, z, primitives, payloads,
        );
        dist += period;
    }
}

#[cfg(test)]
mod stroke_tests {
    use super::*;

    #[test]
    fn cubic_bezier_stroke_emits_padded_curve_primitives() {
        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        cubic_bezier_stroke(
            Vec2::new(0.0, 100.0),
            Vec2::new(40.0, 0.0),
            Vec2::new(60.0, 100.0),
            Vec2::new(100.0, 0.0),
            2.0,
            Token::PRIMARY,
            1.0,
            10,
            &mut primitives,
            &mut payloads,
        );
        assert!(!primitives.is_empty());
        assert_eq!(primitives.len(), payloads.len());
        assert!(primitives.iter().all(|p| p.prim_type() == PrimType::Curve));
    }

    #[test]
    fn polyline_and_dashed_line_emit_curve_primitives() {
        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        polyline_stroke(
            &[[0.0, 0.0], [20.0, 10.0], [40.0, 0.0]],
            1.5,
            Token::PRIMARY,
            1.0,
            10,
            &mut primitives,
            &mut payloads,
        );
        assert_eq!(primitives.len(), 2);
        assert_eq!(payloads.len(), 2);

        let before = primitives.len();
        dashed_line_stroke(
            [0.0, 0.0],
            [30.0, 0.0],
            1.0,
            6.0,
            4.0,
            Token::WARNING,
            0.9,
            11,
            &mut primitives,
            &mut payloads,
        );
        assert_eq!(primitives.len() - before, 3);
        assert_eq!(primitives.len(), payloads.len());
    }

    #[test]
    fn glyphs_with_opacity_packs_and_clamps_opacity() {
        let quad = GlyphQuad {
            rect: Rect::new(4.0, 6.0, 8.0, 12.0),
            uv: [0.0, 0.0, 0.5, 0.5],
            layer: 0,
            msdf: false,
            color: false,
            phase: 0,
        };
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        glyphs(&[quad], Token::TEXT_PRIMARY, 10, &mut prims, &mut payloads);
        glyphs_with_opacity(
            &[quad],
            Token::TEXT_PRIMARY,
            0.45,
            10,
            &mut prims,
            &mut payloads,
        );
        glyphs_with_opacity(
            &[quad],
            Token::TEXT_PRIMARY,
            1.5,
            10,
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 3);
        assert!((prims[0].opacity() - 1.0).abs() < 0.01);
        assert!((prims[1].opacity() - 0.45).abs() < 0.02);
        assert!((prims[2].opacity() - 1.0).abs() < 0.01);
    }

    #[test]
    fn is_filled_with_ignores_same_sized_focus_ring() {
        let rect = Rect::new(10.0, 20.0, 140.0, 32.0);
        let bg = surface(rect, 4.0, Token::ACCENT, 10);
        let ring_focused = instance(
            rect,
            [4.0; 4],
            Token::NONE,
            Token::FOCUS_RING,
            2.0,
            0.0,
            PrimType::Stroke,
            SubElement::FocusRing,
            11,
        );
        let mut ring_unfocused = ring_focused;
        ring_unfocused.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(11, 0.0);
        let prims = [ring_focused, ring_unfocused, bg];

        let matched: Vec<_> = prims
            .iter()
            .filter(|p| p.size == [rect.width(), rect.height()] && p.is_filled_with(Token::ACCENT))
            .collect();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].prim_type(), PrimType::RoundedRect);
        assert!(!ring_focused.is_filled_with(Token::FOCUS_RING));
        assert!(!ring_focused.is_filled_with(Token::NONE));
        assert!(!ring_unfocused.is_filled_with(Token::FOCUS_RING));
    }
}
