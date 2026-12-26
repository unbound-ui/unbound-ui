use std::collections::HashMap;
use std::time::Duration;

use unbound_app::CursorKind;
use unbound_app::{
    LoadingGateState, LoadingPlaceholder, LoadingTierPolicy, MotionPolicy, SKELETON_PERIOD,
    SkeletonDesc, SkeletonState,
};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform,
    ImageChannelMask, PrimFlags, PrimType, SubElement,
};
use unbound_gpu::{CompareDiffParams, GpuCompareDiffParams, GpuInspectorParams, ViewportId};
use unbound_icons::{IconAtlas, IconRenderOptions, IconSource};
use unbound_math::{Rect, Vec2, f16};
use unbound_theme::{CornerContext, Token};
use unbound_widgets::ergonomics::UiWidget;
use unbound_widgets::overlay::BackdropRequest;
use unbound_widgets::primitive::{glyphs as emit_glyphs, outlined, surface, surface_radii};
use unbound_widgets::{
    ContainerCornerScope, ControlState, IconEmitContext, OverlaySurface, TextCtx, WidgetOutput,
};

use crate::text::{
    GlyphCache, GlyphQuad, TextEngine, TextSystem, shape_elided_with, shape_line_with,
    text_ctx_with,
};

#[derive(Debug, Clone)]
pub(crate) struct CanvasCustomViewport {
    pub viewport_id: ViewportId,
    pub rect: Rect,
    pub radius: [f32; 4],
    pub border_width: f32,
    pub border_color: Token,
    pub tint: Token,
    pub opacity: f32,
    pub render_scale: f32,
    pub placeholder_color: Token,
    pub fallback_external_texture: Option<u64>,
    pub texture_slot: Option<u32>,
    pub interactive: bool,
    pub suppress_middle_auto_scroll: bool,
    pub consume_wheel: bool,
    pub cursor: CursorKind,
    pub alt: String,
    pub z: u16,
    pub prim_range: core::ops::Range<usize>,
}

pub use unbound_app::TextHitSpan;

#[inline]
fn apply_opaque_surface_flag_to(prim: &mut GpuPrimitiveInstance, opaque_surface: bool) {
    if !opaque_surface {
        return;
    }
    prim.prim_type_and_flags |= u32::from(PrimFlags::OPAQUE_SURFACE.bits()) << 16;
}

struct OpaqueSurfaceScopeGuard<'c, 'a> {
    canvas: &'c mut UiCanvas<'a>,
    prev_depth: u32,
}

impl Drop for OpaqueSurfaceScopeGuard<'_, '_> {
    fn drop(&mut self) {
        self.canvas.opaque_surface_depth = self.prev_depth;
    }
}

enum CanvasText<'a> {
    System(&'a mut TextSystem),
    Shared {
        engine: &'a mut TextEngine,
        cache: &'a mut GlyphCache,
        atlas_clock: u64,
    },
}

impl CanvasText<'_> {
    fn shape_line(
        &mut self,
        text: &str,
        origin: Vec2,
        font_size: f32,
        scale: f32,
    ) -> Vec<GlyphQuad> {
        match self {
            Self::System(sys) => sys.shape_line(text, origin, font_size, scale),
            Self::Shared { engine, cache, .. } => {
                shape_line_with(engine, cache, text, origin, font_size, scale)
            }
        }
    }

    fn shape_elided(
        &mut self,
        text: &str,
        rect: Rect,
        font_size: f32,
        scale: f32,
    ) -> Vec<GlyphQuad> {
        match self {
            Self::System(sys) => sys.shape_elided(text, rect, font_size, scale),
            Self::Shared { engine, cache, .. } => {
                shape_elided_with(engine, cache, text, rect, font_size, scale)
            }
        }
    }

    fn text_ctx(&mut self, scale: f32) -> TextCtx<'_> {
        match self {
            Self::System(sys) => sys.text_ctx(scale),
            Self::Shared {
                engine,
                cache,
                atlas_clock,
            } => text_ctx_with(engine, cache, *atlas_clock, scale),
        }
    }
}

pub struct UiCanvas<'a> {
    pub(crate) primitives: Vec<GpuPrimitiveInstance>,
    pub(crate) transforms: Vec<GpuTransform>,
    pub(crate) clips: Vec<GpuClipNode>,
    pub(crate) payloads: Vec<GpuPayload>,
    pub(crate) inspector_params: Vec<GpuInspectorParams>,
    pub(crate) compare_diff_params: Vec<GpuCompareDiffParams>,
    pub(crate) backdrops: Vec<BackdropRequest>,
    pub(crate) semantic_regions: Vec<unbound_app::SemanticRegion>,
    pub(crate) custom_viewports: Vec<CanvasCustomViewport>,
    pub(crate) text_arena: String,
    pub(crate) text_spans: Vec<TextHitSpan>,
    viewport_slots: Option<&'a HashMap<ViewportId, u32>>,
    clip_stack: Vec<u32>,
    opaque_surface_depth: u32,
    container_stack: Vec<ContainerCornerScope>,
    next_depth: u16,
    scale: f32,
    high_contrast: bool,
    corner_context: CornerContext,
    surface_context: unbound_widgets::SurfaceContext,
    animation_requested: bool,
    discrete_wake_in: Option<Duration>,
    elapsed_secs: f64,
    shimmer_phase: f32,
    spinner_phase: f32,
    motion_policy: MotionPolicy,
    reduced_motion: bool,
    text: CanvasText<'a>,
    icon_atlas: &'a mut IconAtlas,
}

impl std::fmt::Debug for UiCanvas<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiCanvas")
            .field("primitives", &self.primitives.len())
            .field("scale", &self.scale)
            .field("icon_atlas_stats", &self.icon_atlas.stats())
            .finish_non_exhaustive()
    }
}

pub struct CanvasContainerCornerGuard<'g, 'a> {
    canvas: &'g mut UiCanvas<'a>,
}

impl Drop for CanvasContainerCornerGuard<'_, '_> {
    fn drop(&mut self) {
        let _ = self.canvas.pop_container_corner();
    }
}

impl<'a> core::ops::Deref for CanvasContainerCornerGuard<'_, 'a> {
    type Target = UiCanvas<'a>;

    fn deref(&self) -> &Self::Target {
        self.canvas
    }
}

impl core::ops::DerefMut for CanvasContainerCornerGuard<'_, '_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.canvas
    }
}

impl<'a> UiCanvas<'a> {
    pub fn new(text: &'a mut TextSystem, icon_atlas: &'a mut IconAtlas, scale: f32) -> Self {
        Self::from_text_backend(CanvasText::System(text), icon_atlas, scale)
    }

    pub fn with_shared_atlases(
        text_engine: &'a mut TextEngine,
        glyph_cache: &'a mut GlyphCache,
        atlas_clock: u64,
        icon_atlas: &'a mut IconAtlas,
        scale: f32,
    ) -> Self {
        Self::from_text_backend(
            CanvasText::Shared {
                engine: text_engine,
                cache: glyph_cache,
                atlas_clock,
            },
            icon_atlas,
            scale,
        )
    }

    fn from_text_backend(text: CanvasText<'a>, icon_atlas: &'a mut IconAtlas, scale: f32) -> Self {
        Self {
            primitives: Vec::with_capacity(128),
            transforms: vec![GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            inspector_params: Vec::new(),
            compare_diff_params: Vec::new(),
            backdrops: Vec::new(),
            semantic_regions: Vec::new(),
            custom_viewports: Vec::new(),
            text_arena: String::new(),
            text_spans: Vec::new(),
            viewport_slots: None,
            clip_stack: Vec::new(),
            opaque_surface_depth: 0,
            container_stack: Vec::new(),
            next_depth: 10,
            scale: if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            },
            high_contrast: false,
            corner_context: CornerContext::default(),
            surface_context: unbound_widgets::SurfaceContext::default()
                .with_supports_backdrop(true),
            animation_requested: false,
            discrete_wake_in: None,
            elapsed_secs: 0.0,
            shimmer_phase: 0.0,
            spinner_phase: 0.0,
            motion_policy: MotionPolicy::normal(),
            reduced_motion: false,
            text,
            icon_atlas,
        }
    }

    #[must_use]
    pub const fn with_high_contrast(mut self, high_contrast: bool) -> Self {
        self.high_contrast = high_contrast;
        self
    }

    pub fn set_high_contrast(&mut self, high_contrast: bool) {
        self.high_contrast = high_contrast;
    }

    #[must_use]
    pub const fn with_corner_context(mut self, corner: CornerContext) -> Self {
        self.corner_context = corner;
        self.surface_context.corner = corner;
        self
    }

    #[must_use]
    pub const fn with_surface_context(
        mut self,
        surface_context: unbound_widgets::SurfaceContext,
    ) -> Self {
        self.corner_context = surface_context.corner;
        self.surface_context = surface_context;
        self
    }

    pub const fn set_corner_context(&mut self, corner: CornerContext) {
        self.corner_context = corner;
    }

    #[must_use]
    pub const fn corner_context(&self) -> CornerContext {
        self.corner_context
    }

    #[must_use]
    pub fn with_animation_context(mut self, elapsed_secs: f64, reduced_motion: bool) -> Self {
        self.elapsed_secs = if elapsed_secs.is_finite() && elapsed_secs >= 0.0 {
            elapsed_secs
        } else {
            0.0
        };
        self.reduced_motion = reduced_motion;
        self.motion_policy = if reduced_motion {
            MotionPolicy::reduced()
        } else {
            MotionPolicy::normal()
        };
        self.recompute_global_phases();
        self
    }

    #[must_use]
    pub fn with_motion_policy(mut self, policy: MotionPolicy) -> Self {
        self.motion_policy = policy;
        self.reduced_motion = policy.reduced_motion;
        self.recompute_global_phases();
        self
    }

    fn recompute_global_phases(&mut self) {
        if self.motion_policy.reduced_motion {
            self.shimmer_phase = 0.0;
            self.spinner_phase = 0.0;
        } else {
            let scaled = self.elapsed_secs * f64::from(self.motion_policy.speed_scale.max(0.0));
            self.shimmer_phase = ((scaled.rem_euclid(f64::from(SKELETON_PERIOD)))
                / f64::from(SKELETON_PERIOD)) as f32;
            self.spinner_phase = ((scaled.rem_euclid(1.2)) / 1.2) as f32;
        }
    }

    #[must_use]
    pub const fn shimmer_phase(&self) -> f32 {
        self.shimmer_phase
    }

    #[must_use]
    pub const fn spinner_phase(&self) -> f32 {
        self.spinner_phase
    }

    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    pub fn request_animation_frame(&mut self) {
        self.animation_requested = true;
    }

    pub fn request_discrete_wake_after(&mut self, delay: Duration) {
        let clamped = delay.max(Duration::from_millis(1));
        self.discrete_wake_in = Some(
            self.discrete_wake_in
                .map_or(clamped, |prev| prev.min(clamped)),
        );
    }

    #[must_use]
    pub const fn animation_requested(&self) -> bool {
        self.animation_requested
    }

    #[must_use]
    pub const fn discrete_wake_in(&self) -> Option<Duration> {
        self.discrete_wake_in
    }

    pub fn push_raw_background_layer(
        &mut self,
        primitives: &[GpuPrimitiveInstance],
        payloads: &[GpuPayload],
    ) {
        if primitives.is_empty() {
            return;
        }
        let payload_offset = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        self.payloads.extend_from_slice(payloads);
        let clip = self.current_clip();
        self.primitives.reserve(primitives.len());
        for &raw in primitives {
            let mut prim = raw;
            if unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                && prim.extra_payload_idx != u32::MAX
            {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_offset);
            }
            prim.clip_idx = clip;
            self.primitives.push(prim);
        }
    }

    fn apply_corner_to_prim(&self, prim: &mut GpuPrimitiveInstance) {
        if prim.is_corner_exempt() {
            return;
        }
        let effective_n = self.corner_context.settings.effective_n();
        match prim.prim_type() {
            PrimType::ConcaveCorner => {
                if self.corner_context.settings.is_sharp() {
                    prim.corner_radii = [0; 4];
                } else {
                    prim.set_corner_n(effective_n);
                }
            }
            PrimType::RoundedRect | PrimType::Image | PrimType::Stroke | PrimType::Shadow => {
                let radii = f16::unpack_radii(prim.corner_radii);
                let scaled = self.corner_context.apply_to_radii(radii, false);
                prim.corner_radii = f16::pack_radii(scaled);
                prim.set_corner_n(effective_n);
            }
            PrimType::Glyph
            | PrimType::GlyphColor
            | PrimType::Curve
            | PrimType::Line
            | PrimType::ProceduralGrid
            | PrimType::Triangle
            | PrimType::Arc => {}
        }
    }

    const NOOP_ROUNDED_CLIP: [f32; 4] = unbound_gpu::NOOP_ROUNDED_CLIP;

    fn apply_corner_to_clip_node(&self, clip: &mut GpuClipNode) {
        if clip.is_corner_exempt() {
            return;
        }
        let effective_n = self.corner_context.settings.effective_n();
        if clip.radii_0 != [0; 4] {
            let r0 = f16::unpack_radii(clip.radii_0);
            clip.radii_0 = f16::pack_radii(self.corner_context.apply_to_radii(r0, false));
        }
        if clip.radii_0 == [0; 4] {
            clip.rounded_clip_0 = Self::NOOP_ROUNDED_CLIP;
        }
        if clip.radii_1 != [0; 4] {
            let r1 = f16::unpack_radii(clip.radii_1);
            clip.radii_1 = f16::pack_radii(self.corner_context.apply_to_radii(r1, false));
        }
        if clip.radii_1 == [0; 4] {
            clip.rounded_clip_1 = Self::NOOP_ROUNDED_CLIP;
        }
        clip.set_corner_n_pair(effective_n, effective_n);
    }

    pub fn with_icon_atlas(
        text: &'a mut TextSystem,
        icon_atlas: &'a mut IconAtlas,
        scale: f32,
    ) -> Self {
        Self::new(text, icon_atlas, scale)
    }

    fn alloc_depth(&mut self) -> u16 {
        let z = self.next_depth;
        self.next_depth = self.next_depth.saturating_add(1);
        z
    }

    fn current_clip(&self) -> u32 {
        self.clip_stack.last().copied().unwrap_or(CLIP_NONE)
    }

    pub fn push_clip(&mut self, rect: Rect) {
        let idx = self.clips.len() as u32;
        self.clips.push(GpuClipNode::from_aabb([
            rect.origin.x,
            rect.origin.y,
            rect.origin.x + rect.size.x,
            rect.origin.y + rect.size.y,
        ]));
        self.clip_stack.push(idx);
    }

    pub fn push_rounded_clip(&mut self, rect: Rect, radius: f32) {
        self.push_rounded_clip_radii(rect, [radius; 4]);
    }

    pub fn push_rounded_clip_radii(&mut self, rect: Rect, radii: [f32; 4]) {
        let resolved = self.corner_context.resolve_radii(radii, false);
        self.push_rounded_clip_radii_with_corner_n(rect, resolved.radii, resolved.corner_n);
    }

    pub fn push_rounded_clip_with_corner_n(&mut self, rect: Rect, radius: f32, corner_n: f32) {
        self.push_rounded_clip_radii_with_corner_n(rect, [radius; 4], corner_n);
    }

    pub fn push_rounded_clip_radii_with_corner_n(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        corner_n: f32,
    ) {
        let idx = self.clips.len() as u32;
        let mut node = GpuClipNode::from_aabb([
            rect.origin.x,
            rect.origin.y,
            rect.origin.x + rect.size.x,
            rect.origin.y + rect.size.y,
        ]);
        let sanitized = radii.map(|r| if r.is_finite() && r > 0.0 { r } else { 0.0 });
        if sanitized.iter().any(|&r| r > 0.0) {
            let packed = f16::pack_radii(sanitized);
            if packed != [0; 4] {
                let half_w = (rect.size.x * 0.5).max(0.0);
                let half_h = (rect.size.y * 0.5).max(0.0);
                node.rounded_clip_0 = [
                    rect.origin.x + half_w,
                    rect.origin.y + half_h,
                    half_w,
                    half_h,
                ];
                node.radii_0 = packed;
            }
        }
        node.set_corner_n_pair(corner_n, corner_n);
        node.set_corner_exempt(true);
        self.clips.push(node);
        self.clip_stack.push(idx);
    }

    pub fn pop_clip(&mut self) {
        let _ = self.clip_stack.pop();
    }

    #[inline]
    #[must_use]
    pub const fn in_opaque_surface_scope(&self) -> bool {
        self.opaque_surface_depth > 0
    }

    pub fn with_opaque_surface<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let guard = OpaqueSurfaceScopeGuard {
            prev_depth: self.opaque_surface_depth,
            canvas: self,
        };
        guard.canvas.opaque_surface_depth = guard.prev_depth.saturating_add(1);
        f(guard.canvas)
    }

    #[inline]
    fn apply_opaque_surface_flag(&self, prim: &mut GpuPrimitiveInstance) {
        apply_opaque_surface_flag_to(prim, self.opaque_surface_depth > 0);
    }

    pub fn push_container_corner(
        &mut self,
        rect: Rect,
        base_radii: [f32; 4],
    ) -> ContainerCornerScope {
        let scope = ContainerCornerScope::from_base(rect, base_radii, self.corner_context);
        self.container_stack.push(scope);
        scope
    }

    pub fn pop_container_corner(&mut self) -> Option<ContainerCornerScope> {
        self.container_stack.pop()
    }

    #[must_use]
    pub fn current_container_corner(&self) -> Option<ContainerCornerScope> {
        self.container_stack.last().copied()
    }

    pub fn with_container_corner<R>(
        &mut self,
        rect: Rect,
        base_radii: [f32; 4],
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let mut guard = self.container_corner_guard(rect, base_radii);
        f(&mut guard)
    }

    #[must_use]
    pub fn container_corner_guard<'g>(
        &'g mut self,
        rect: Rect,
        base_radii: [f32; 4],
    ) -> CanvasContainerCornerGuard<'g, 'a> {
        let _ = self.push_container_corner(rect, base_radii);
        CanvasContainerCornerGuard { canvas: self }
    }

    #[must_use]
    pub fn resolve_concentric_inner(
        &self,
        child_rect: Rect,
        fallback_base_radii: [f32; 4],
    ) -> unbound_theme::ResolvedCorner {
        if let Some(scope) = self.current_container_corner() {
            scope.resolve_inner(child_rect, fallback_base_radii, self.corner_context)
        } else {
            self.corner_context
                .resolve_radii(fallback_base_radii, false)
        }
    }

    pub fn register_semantic_region(&mut self, region: unbound_app::SemanticRegion) {
        self.semantic_regions.push(region);
    }

    #[must_use]
    pub fn semantic_regions(&self) -> &[unbound_app::SemanticRegion] {
        &self.semantic_regions
    }

    pub fn rect(&mut self, rect: Rect, radius: f32, fill: Token) {
        self.rect_radii(rect, [radius; 4], fill);
    }

    pub fn rect_radii(&mut self, rect: Rect, radii: [f32; 4], fill: Token) {
        let z = self.alloc_depth();
        let mut prim = surface_radii(rect, radii, fill, z);
        self.apply_corner_to_prim(&mut prim);
        prim.clip_idx = self.current_clip();
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    pub fn concentric_rect(&mut self, rect: Rect, fallback_base_radii: [f32; 4], fill: Token) {
        let resolved = self.resolve_concentric_inner(rect, fallback_base_radii);
        let z = self.alloc_depth();
        let mut prim =
            surface_radii(rect, resolved.radii, fill, z).with_corner_n(resolved.corner_n);
        prim.clip_idx = self.current_clip();
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    pub fn rect_with_corner_n(&mut self, rect: Rect, radius: f32, corner_n: f32, fill: Token) {
        let z = self.alloc_depth();
        let mut prim = surface(rect, radius, fill, z)
            .with_corner_n(corner_n)
            .with_corner_exempt();
        prim.clip_idx = self.current_clip();
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    pub fn rect_alpha(&mut self, rect: Rect, radius: f32, fill: Token, opacity: f32) {
        self.rect_radii_alpha(rect, [radius; 4], fill, opacity);
    }

    pub fn rect_radii_alpha(&mut self, rect: Rect, radii: [f32; 4], fill: Token, opacity: f32) {
        let alpha = opacity.clamp(0.0, 1.0);
        if alpha <= 0.0 || rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return;
        }
        let z = self.alloc_depth();
        let mut prim = surface_radii(rect, radii, fill, z);
        self.apply_corner_to_prim(&mut prim);
        prim.clip_idx = self.current_clip();
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha);
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    pub fn outlined(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Token,
        border: Token,
        border_width: f32,
    ) {
        let z = self.alloc_depth();
        let mut prim = outlined(rect, radius, fill, border, border_width, 0.0, z);
        self.apply_corner_to_prim(&mut prim);
        prim.clip_idx = self.current_clip();
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    pub fn outlined_with_corner_n(
        &mut self,
        rect: Rect,
        radius: f32,
        corner_n: f32,
        fill: Token,
        border: Token,
        border_width: f32,
    ) {
        let z = self.alloc_depth();
        let mut prim = outlined(rect, radius, fill, border, border_width, 0.0, z)
            .with_corner_n(corner_n)
            .with_corner_exempt();
        prim.clip_idx = self.current_clip();
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    pub fn outlined_alpha(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Token,
        border: Token,
        border_width: f32,
        opacity: f32,
    ) {
        let alpha = opacity.clamp(0.0, 1.0);
        if alpha <= 0.0 || rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return;
        }
        let z = self.alloc_depth();
        let mut prim = outlined(rect, radius, fill, border, border_width, 0.0, z);
        self.apply_corner_to_prim(&mut prim);
        prim.clip_idx = self.current_clip();
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha);
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    #[must_use]
    pub fn backdrops(&self) -> &[BackdropRequest] {
        &self.backdrops
    }

    pub fn push_backdrop(&mut self, mut request: BackdropRequest) {
        request.corner_radii = self
            .corner_context
            .apply_to_radii(request.corner_radii, false);
        request.corner_n = self.corner_context.settings.effective_n();
        if request.z == 0 {
            request.z = self.next_depth;
        }
        self.backdrops.push(request);
    }

    pub fn image(&mut self, rect: Rect, slot: u32, radius: f32, opacity: f32) {
        let alpha = opacity.clamp(0.0, 1.0);
        if alpha <= 0.0 || rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return;
        }
        let z = self.alloc_depth();
        let payload_idx = self.payloads.len() as u32;
        self.payloads.push(GpuPayload::image_with_channel(
            [0.0, 0.0],
            [1.0, 1.0],
            ImageChannelMask::Rgba,
            true,
        ));
        let mut prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [rect.origin.x, rect.origin.y],
            size: [rect.size.x, rect.size.y],
            corner_radii: f16::pack_radii([radius.max(0.0); 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: self.current_clip(),
            fill_token_or_uv: u32::from(Token::NONE.raw()),
            border_token_or_tex: slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Image,
                BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, alpha),
            extra_payload_idx: payload_idx,
        };
        self.apply_corner_to_prim(&mut prim);
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    pub fn push_compare_diff_params(&mut self, params: GpuCompareDiffParams) -> u32 {
        let idx = u32::try_from(self.compare_diff_params.len()).unwrap_or(u32::MAX);
        self.compare_diff_params.push(params);
        idx
    }

    pub fn image_with_compare_diff(
        &mut self,
        rect: Rect,
        primary_slot: u32,
        secondary_slot: u32,
        params: &CompareDiffParams,
        radius: f32,
        opacity: f32,
    ) {
        let alpha = opacity.clamp(0.0, 1.0);
        if alpha <= 0.0 || rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return;
        }
        let z = self.alloc_depth();
        let mut resolved_params = *params;
        if resolved_params.mode == unbound_gpu::CompareMode::Wipe
            && resolved_params.screen_space_wipe
            && resolved_params.wipe_clip_rect.is_none()
        {
            resolved_params.wipe_clip_rect =
                Some([rect.origin.x, rect.origin.y, rect.size.x, rect.size.y]);
        }
        let cmp_idx = self.push_compare_diff_params(resolved_params.to_gpu_params(secondary_slot));
        let payload_idx = self.payloads.len() as u32;
        self.payloads.push(
            GpuPayload::image_with_channel([0.0, 0.0], [1.0, 1.0], ImageChannelMask::Rgba, true)
                .with_compare_diff_idx(cmp_idx),
        );
        let mut prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [rect.origin.x, rect.origin.y],
            size: [rect.size.x, rect.size.y],
            corner_radii: f16::pack_radii([radius.max(0.0); 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: self.current_clip(),
            fill_token_or_uv: u32::from(Token::NONE.raw()),
            border_token_or_tex: primary_slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Image,
                BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, alpha),
            extra_payload_idx: payload_idx,
        };
        self.apply_corner_to_prim(&mut prim);
        self.apply_opaque_surface_flag(&mut prim);
        self.primitives.push(prim);
    }

    pub fn wipe_overlay(
        &mut self,
        node: u64,
        spec: &unbound_widgets::WipeOverlaySpec,
        state: ControlState,
    ) -> unbound_widgets::SolvedWipeOverlay {
        let mut local_spec = *spec;
        if local_spec.z == 0 {
            local_spec.z = self.alloc_depth();
        }
        local_spec.hovered |= matches!(
            state.phase,
            unbound_widgets::PointerPhase::Hovered | unbound_widgets::PointerPhase::Pressed
        );
        local_spec.dragging |= matches!(state.phase, unbound_widgets::PointerPhase::Pressed);
        let solved = local_spec.solve();
        let out = unbound_widgets::paint_wipe_overlay(node, &local_spec);
        let clip_idx = self.current_clip();
        let payload_base = self.payloads.len() as u32;
        self.payloads.extend(out.payloads);
        for mut prim in out.primitives {
            prim.clip_idx = clip_idx;
            if prim.extra_payload_idx != u32::MAX {
                prim.extra_payload_idx = payload_base.saturating_add(prim.extra_payload_idx);
            }
            self.apply_opaque_surface_flag(&mut prim);
            self.primitives.push(prim);
        }
        solved
    }

    pub fn custom_viewport(&mut self, rect: Rect, desc: &unbound_widgets::CustomViewportDesc<'_>) {
        let valid_rect = rect.origin.x.is_finite()
            && rect.origin.y.is_finite()
            && rect.size.x.is_finite()
            && rect.size.y.is_finite()
            && rect.size.x > 0.0
            && rect.size.y > 0.0;
        if !valid_rect {
            return;
        }
        let resolved_slot = desc.texture_slot.or_else(|| {
            self.viewport_slots
                .and_then(|slots| slots.get(&desc.viewport_id).copied())
        });
        let node_key = 0x4356_5000_0000_0000_u64 ^ desc.viewport_id.raw();
        let resolved_desc = unbound_widgets::CustomViewportDesc {
            viewport_id: desc.viewport_id,
            size: rect.size,
            radius: desc.radius,
            border_width: desc.border_width,
            border_color: desc.border_color,
            tint: desc.tint,
            opacity: desc.opacity,
            render_scale: desc.render_scale,
            placeholder_color: desc.placeholder_color,
            fallback_external_texture: desc.fallback_external_texture,
            texture_slot: resolved_slot,
            interactive: desc.interactive,
            suppress_middle_auto_scroll: desc.suppress_middle_auto_scroll,
            consume_wheel: desc.consume_wheel,
            cursor: desc.cursor,
            alt: desc.alt,
            z: 0,
        };
        let out = unbound_widgets::emit_custom_viewport(
            node_key,
            rect,
            &resolved_desc,
            ControlState::default(),
        );
        let prim_start = self.primitives.len();
        self.widget(out);
        let prim_end = self.primitives.len();
        let assigned_z = self
            .primitives
            .get(prim_start)
            .map_or(self.next_depth, GpuPrimitiveInstance::depth_u16);
        self.custom_viewports.push(CanvasCustomViewport {
            viewport_id: desc.viewport_id,
            rect,
            radius: desc.radius,
            border_width: desc.border_width,
            border_color: desc.border_color,
            tint: desc.tint,
            opacity: desc.opacity,
            render_scale: desc.render_scale,
            placeholder_color: desc.placeholder_color,
            fallback_external_texture: desc.fallback_external_texture,
            texture_slot: resolved_slot,
            interactive: desc.interactive,
            suppress_middle_auto_scroll: desc.suppress_middle_auto_scroll,
            consume_wheel: desc.consume_wheel,
            cursor: desc.cursor,
            alt: desc.alt.to_owned(),
            z: assigned_z,
            prim_range: prim_start..prim_end,
        });
    }

    pub fn icon(&mut self, rect: Rect, source: &IconSource, color: Token) {
        self.icon_with_options(rect, source, IconRenderOptions::new(color));
    }

    pub fn icon_with_options(
        &mut self,
        rect: Rect,
        source: &IconSource,
        mut options: IconRenderOptions,
    ) {
        let z = self.alloc_depth();
        options.z = z;
        let clip = self.current_clip();
        let start = self.primitives.len();
        let scale = self.scale;
        let mut text_ctx = self.text.text_ctx(scale);
        let extractor = |kind: &unbound_icons::SystemIconKind, phys: u32| {
            unbound_platform::extract_system_icon_rgba(kind, phys).map(|p| p.rgba)
        };
        let mut shaper =
            |glyph: &str, target: Rect, size: f32| text_ctx.shape_symbol_glyph(glyph, target, size);
        if self.reduced_motion {
            options.reduced_motion = true;
        }
        if let IconSource::Animated(anim) = source {
            if anim.preset.is_continuous()
                && !anim.reduced_motion
                && !options.reduced_motion
                && !self.reduced_motion
            {
                self.animation_requested = true;
            }
        }
        let mut icon_ctx = IconEmitContext::new(self.icon_atlas, scale)
            .with_high_contrast(self.high_contrast)
            .with_system_extractor(&extractor)
            .with_symbol_shaper(&mut shaper);
        icon_ctx.emit_icon(
            source,
            rect,
            options,
            &mut self.primitives,
            &mut self.payloads,
        );
        let opaque_surface = self.opaque_surface_depth > 0;
        let mut max_z = z;
        for prim in &mut self.primitives[start..] {
            prim.clip_idx = clip;
            apply_opaque_surface_flag_to(prim, opaque_surface);
            max_z = max_z.max(prim.depth_u16());
        }
        self.next_depth = max_z.saturating_add(1);
    }

    #[must_use]
    pub fn with_text_arena_bufs(
        mut self,
        mut text_arena: String,
        mut text_spans: Vec<TextHitSpan>,
    ) -> Self {
        text_arena.clear();
        text_spans.clear();
        self.text_arena = text_arena;
        self.text_spans = text_spans;
        self
    }

    #[must_use]
    pub fn take_text_arena_bufs(&mut self) -> (String, Vec<TextHitSpan>) {
        (
            core::mem::take(&mut self.text_arena),
            core::mem::take(&mut self.text_spans),
        )
    }

    #[must_use]
    pub fn clip_aabbs(&self) -> Vec<[f32; 4]> {
        if self.text_spans.is_empty() {
            Vec::new()
        } else {
            self.clips.iter().map(|clip| clip.aabb_clip).collect()
        }
    }

    pub fn clear_text_arena(&mut self) {
        self.text_arena.clear();
        self.text_spans.clear();
    }

    #[must_use]
    pub fn text_spans(&self) -> &[TextHitSpan] {
        &self.text_spans
    }

    #[must_use]
    pub fn text_arena(&self) -> &str {
        &self.text_arena
    }

    #[must_use]
    pub fn text_hit_test(&self, pos: Vec2) -> Option<&str> {
        let mut best: Option<&TextHitSpan> = None;
        for span in &self.text_spans {
            if !span.rect.contains_point(pos) {
                continue;
            }
            if span.clip_idx != CLIP_NONE {
                if let Some(clip) = self.clips.get(span.clip_idx as usize) {
                    let [min_x, min_y, max_x, max_y] = clip.aabb_clip;
                    if pos.x < min_x || pos.x > max_x || pos.y < min_y || pos.y > max_y {
                        continue;
                    }
                    let rect_max = span.rect.max();
                    if rect_max.x <= min_x
                        || span.rect.origin.x >= max_x
                        || rect_max.y <= min_y
                        || span.rect.origin.y >= max_y
                    {
                        continue;
                    }
                }
            }
            let replace = match best {
                None => true,
                Some(prev) => span.z >= prev.z,
            };
            if replace {
                best = Some(span);
            }
        }
        best.and_then(|span| self.text_arena.get(span.start..span.end))
    }

    fn record_text_span(&mut self, rect: Rect, clip_idx: u32, z: u16, content: &str) {
        if content.is_empty() || rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return;
        }
        let start = self.text_arena.len();
        self.text_arena.push_str(content);
        let end = self.text_arena.len();
        self.text_spans.push(TextHitSpan {
            rect,
            clip_idx,
            z,
            start,
            end,
        });
    }

    pub fn text(&mut self, origin: Vec2, content: &str, font_size: f32, color: Token) {
        let quads = self.text.shape_line(content, origin, font_size, self.scale);
        if quads.is_empty() {
            return;
        }
        let z = self.alloc_depth();
        let clip = self.current_clip();
        let opaque_surface = self.opaque_surface_depth > 0;
        let start = self.primitives.len();
        emit_glyphs(&quads, color, z, &mut self.primitives, &mut self.payloads);
        for prim in &mut self.primitives[start..] {
            prim.clip_idx = clip;
            apply_opaque_surface_flag_to(prim, opaque_surface);
        }
        if !content.is_empty() {
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for q in &quads {
                let qmax = q.rect.max();
                min_x = min_x.min(q.rect.origin.x);
                min_y = min_y.min(q.rect.origin.y);
                max_x = max_x.max(qmax.x);
                max_y = max_y.max(qmax.y);
            }
            if min_x.is_finite() && min_y.is_finite() && max_x > min_x && max_y > min_y {
                self.record_text_span(
                    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y),
                    clip,
                    z,
                    content,
                );
            }
        }
    }

    pub fn text_elided(&mut self, rect: Rect, content: &str, font_size: f32, color: Token) {
        self.text_elided_alpha(rect, content, font_size, color, 1.0);
    }

    pub fn text_elided_alpha(
        &mut self,
        rect: Rect,
        content: &str,
        font_size: f32,
        color: Token,
        opacity: f32,
    ) {
        let alpha = opacity.clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let quads = self.text.shape_elided(content, rect, font_size, self.scale);
        if quads.is_empty() {
            return;
        }
        let z = self.alloc_depth();
        let clip = self.current_clip();
        let opaque_surface = self.opaque_surface_depth > 0;
        let start = self.primitives.len();
        emit_glyphs(&quads, color, z, &mut self.primitives, &mut self.payloads);
        for prim in &mut self.primitives[start..] {
            prim.clip_idx = clip;
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha);
            apply_opaque_surface_flag_to(prim, opaque_surface);
        }
        self.record_text_span(rect, clip, z, content);
    }

    pub fn widget(&mut self, mut output: WidgetOutput) {
        if !output.icons.is_empty() || output.overlays.iter().any(|ov| !ov.icons.is_empty()) {
            let scale = self.scale;
            let mut text_ctx = self.text.text_ctx(scale);
            let extractor = |kind: &unbound_icons::SystemIconKind, phys: u32| {
                unbound_platform::extract_system_icon_rgba(kind, phys).map(|p| p.rgba)
            };
            let mut shaper = |glyph: &str, target: Rect, size: f32| {
                text_ctx.shape_symbol_glyph(glyph, target, size)
            };
            let mut icon_ctx = IconEmitContext::new(self.icon_atlas, scale)
                .with_high_contrast(self.high_contrast)
                .with_system_extractor(&extractor)
                .with_symbol_shaper(&mut shaper);
            icon_ctx.resolve_widget_output(&mut output, &mut self.transforms);
        }
        if !output.inspector_params.is_empty() {
            let inspector_offset = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
            if inspector_offset != 0 {
                for payload in &mut output.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload = payload
                            .with_extended_inspector_idx(idx.saturating_add(inspector_offset));
                    }
                }
                for overlay in &mut output.overlays {
                    for payload in &mut overlay.payloads {
                        if let Some(idx) = payload.image_extended_inspector_idx() {
                            *payload = payload
                                .with_extended_inspector_idx(idx.saturating_add(inspector_offset));
                        }
                    }
                }
            }
            self.inspector_params.extend(output.inspector_params);
        }
        let payload_offset = self.payloads.len() as u32;
        self.payloads.extend(output.payloads);

        let clip_offset = self.clips.len() as u32;
        let current_clip = self.current_clip();
        let parent_aabb = (current_clip != CLIP_NONE)
            .then(|| {
                self.clips
                    .get(current_clip as usize)
                    .map(|node| node.aabb_clip)
            })
            .flatten();
        for mut clip_node in output.clips {
            self.apply_corner_to_clip_node(&mut clip_node);
            if let Some(outer) = parent_aabb {
                clip_node.aabb_clip = [
                    clip_node.aabb_clip[0].max(outer[0]),
                    clip_node.aabb_clip[1].max(outer[1]),
                    clip_node.aabb_clip[2].min(outer[2]),
                    clip_node.aabb_clip[3].min(outer[3]),
                ];
            }
            self.clips.push(clip_node);
        }

        let base_z = self.alloc_depth();
        let mut max_z = base_z;
        let opaque_surface = self.opaque_surface_depth > 0;
        let surface_ctx = self.surface_context.with_corner(self.corner_context);
        for chrome in output.surfaces {
            let resolved = chrome.resolve(surface_ctx);
            if let Some(mut req) = resolved.backdrop {
                req.z = base_z;
                self.backdrops.push(req);
            }
            for mut prim in resolved.primitives {
                prim.clip_idx = current_clip;
                let z = base_z.saturating_add(prim.depth_u16().min(100));
                max_z = max_z.max(z);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, prim.opacity());
                apply_opaque_surface_flag_to(&mut prim, opaque_surface);
                self.primitives.push(prim);
            }
        }
        for mut prim in output.primitives {
            self.apply_corner_to_prim(&mut prim);
            if WidgetOutput::primitive_uses_payload(&prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_offset);
            }
            if prim.clip_idx == CLIP_NONE {
                prim.clip_idx = current_clip;
            } else {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_offset);
            }
            let z = base_z.saturating_add(prim.depth_u16().min(100));
            max_z = max_z.max(z);
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, prim.opacity());
            apply_opaque_surface_flag_to(&mut prim, opaque_surface);
            self.primitives.push(prim);
        }
        self.next_depth = max_z.saturating_add(1);

        for overlay in output.overlays {
            let ov_payload_offset = self.payloads.len() as u32;
            self.payloads.extend(overlay.payloads);

            let ov_clip_offset = self.clips.len() as u32;
            for mut clip in overlay.clips {
                self.apply_corner_to_clip_node(&mut clip);
                self.clips.push(clip);
            }
            let bounds_clip = if overlay.clip_to_bounds {
                let idx = self.clips.len() as u32;
                self.clips.push(GpuClipNode::from_aabb([
                    overlay.bounds.origin.x,
                    overlay.bounds.origin.y,
                    overlay.bounds.origin.x + overlay.bounds.size.x,
                    overlay.bounds.origin.y + overlay.bounds.size.y,
                ]));
                idx
            } else {
                CLIP_NONE
            };

            let ov_base_z = self.alloc_depth();
            let mut ov_max_z = ov_base_z;
            let mut has_ov_backdrop = false;
            if let Some(mut req) = overlay.backdrop {
                req.corner_radii = self.corner_context.apply_to_radii(req.corner_radii, false);
                req.corner_n = self.corner_context.settings.effective_n();
                req.z = ov_base_z;
                self.backdrops.push(req);
                has_ov_backdrop = true;
            }
            if let Some(chrome) = overlay.surface_chrome {
                let resolved = chrome.resolve(surface_ctx);
                if !has_ov_backdrop {
                    if let Some(mut req) = resolved.backdrop {
                        req.z = ov_base_z;
                        self.backdrops.push(req);
                    }
                }
                for mut prim in resolved.primitives {
                    prim.clip_idx = bounds_clip;
                    let z = ov_base_z.saturating_add(prim.depth_u16().min(100));
                    ov_max_z = ov_max_z.max(z);
                    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, prim.opacity());
                    apply_opaque_surface_flag_to(&mut prim, opaque_surface);
                    self.primitives.push(prim);
                }
            }
            for mut prim in overlay.primitives {
                self.apply_corner_to_prim(&mut prim);
                if WidgetOutput::primitive_uses_payload(&prim) {
                    prim.extra_payload_idx =
                        prim.extra_payload_idx.saturating_add(ov_payload_offset);
                }
                if prim.clip_idx == CLIP_NONE {
                    prim.clip_idx = bounds_clip;
                } else {
                    prim.clip_idx = prim.clip_idx.saturating_add(ov_clip_offset);
                }
                let z = ov_base_z.saturating_add(prim.depth_u16().min(100));
                ov_max_z = ov_max_z.max(z);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, prim.opacity());
                apply_opaque_surface_flag_to(&mut prim, opaque_surface);
                self.primitives.push(prim);
            }
            self.next_depth = ov_max_z.saturating_add(1);
        }
    }

    pub(crate) fn into_widget_output(
        self,
    ) -> (
        WidgetOutput,
        Vec<BackdropRequest>,
        Vec<CanvasCustomViewport>,
        Vec<GpuCompareDiffParams>,
    ) {
        let primitives = if self.custom_viewports.is_empty() {
            self.primitives
        } else {
            self.primitives
                .into_iter()
                .enumerate()
                .filter_map(|(idx, prim)| {
                    let is_vp = self
                        .custom_viewports
                        .iter()
                        .any(|vp| vp.prim_range.contains(&idx));
                    (!is_vp).then_some(prim)
                })
                .collect()
        };
        let out = WidgetOutput {
            primitives,
            payloads: self.payloads,
            clips: self.clips,
            inspector_params: self.inspector_params,
            ..Default::default()
        };
        (
            out,
            self.backdrops,
            self.custom_viewports,
            self.compare_diff_params,
        )
    }

    pub(crate) fn into_topmost_overlay_output(self, key: u64, bounds: Rect) -> WidgetOutput {
        let mut overlay = OverlaySurface::tooltip(key, bounds).with_clip_to_bounds(false);
        let min_z = self
            .primitives
            .iter()
            .map(GpuPrimitiveInstance::depth_u16)
            .min()
            .unwrap_or(0);
        overlay.primitives = self
            .primitives
            .into_iter()
            .map(|mut prim| {
                let rel_z = prim.depth_u16().saturating_sub(min_z);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(rel_z, prim.opacity());
                prim
            })
            .collect();
        overlay.payloads = self.payloads;
        overlay.clips = self.clips;
        if let Some(first_backdrop) = self.backdrops.into_iter().next() {
            overlay = overlay.with_backdrop(first_backdrop);
        }
        let mut out = WidgetOutput {
            inspector_params: self.inspector_params,
            ..Default::default()
        };
        out.overlays.push(overlay);
        out
    }

    pub fn emit_widget<W: UiWidget>(
        &mut self,
        node_id: u64,
        widget: &W,
        rect: Rect,
        control: ControlState,
        state: &W::State,
    ) {
        if !self.reduced_motion {
            let any_widget = widget as &dyn core::any::Any;
            let wants_anim = any_widget
                .downcast_ref::<unbound_widgets::ProgressDesc>()
                .is_some_and(|p| p.value.is_none())
                || any_widget
                    .downcast_ref::<unbound_widgets::SpinnerDesc>()
                    .is_some_and(unbound_widgets::SpinnerDesc::is_spinning)
                || any_widget
                    .downcast_ref::<unbound_widgets::AnimatedIconDesc>()
                    .is_some_and(unbound_widgets::AnimatedIconDesc::is_continuous_animation)
                || any_widget
                    .downcast_ref::<unbound_widgets::SettingsIconSlotWidget>()
                    .is_some_and(|slot| {
                        matches!(
                            slot.slot,
                            unbound_widgets::SettingsIconSlot::Animated(src)
                                if src.preset.is_continuous() && !src.reduced_motion
                        )
                    });
            if wants_anim {
                self.animation_requested = true;
            }
        }
        let output = {
            let mut text_ctx = self.text.text_ctx(self.scale);
            widget.emit_laid_out(node_id, rect, control, state, &mut text_ctx)
        };
        self.widget(output);
    }

    pub fn spinner(&mut self, desc: &unbound_widgets::SpinnerDesc, control: ControlState) {
        if desc.is_spinning() {
            let mut resolved = desc.clone();
            if self.reduced_motion {
                resolved.phase = 0.0;
            } else {
                self.animation_requested = true;
                resolved.phase = self.spinner_phase;
            }
            self.widget(unbound_widgets::emit_spinner(&resolved, control));
        } else {
            self.widget(unbound_widgets::emit_spinner(desc, control));
        }
    }

    pub fn skeleton(&mut self, rect: Rect, desc: SkeletonDesc) {
        let mut resolved = desc;
        resolved.rect = rect;
        if resolved.animated && !self.motion_policy.reduced_motion {
            if resolved.shared_phase.is_none() {
                resolved = resolved.with_shared_phase(Some(self.shimmer_phase));
            }
            self.animation_requested = true;
        }
        let output = resolved.render_with_policy(&SkeletonState::new(), self.motion_policy);
        self.widget(output);
    }

    pub fn loading_placeholder(
        &mut self,
        rect: Rect,
        placeholder: LoadingPlaceholder,
        tier_policy: &LoadingTierPolicy,
        gate: &LoadingGateState,
    ) {
        if let Some(ms) = gate.next_discrete_wake_ms() {
            self.request_discrete_wake_after(Duration::from_millis(u64::from(ms.max(1))));
        }
        if !gate.show_placeholder() {
            return;
        }
        if gate.needs_continuous_animation(self.motion_policy) {
            self.animation_requested = true;
        }
        let mut resolved = placeholder;
        resolved.rect = rect;
        if resolved.shared_phase.is_none() && !self.motion_policy.reduced_motion {
            resolved = resolved.with_shared_phase(Some(self.shimmer_phase));
        }
        let output = resolved.render_for_tier_policy(tier_policy, gate, self.motion_policy);
        self.widget(output);
    }

    pub fn progress(&mut self, desc: &unbound_widgets::ProgressDesc) {
        let mut state = unbound_widgets::ProgressState::new();
        if let Some(value) = desc.value {
            state.jump_to(value);
        } else if !self
            .motion_policy
            .should_snap_for(unbound_app::MotionCategory::Decorative, false)
        {
            self.animation_requested = true;
            let _ =
                state.tick_with_policy(self.elapsed_secs as f32, None, true, self.motion_policy);
        }
        self.widget(unbound_widgets::emit_progress(desc, &state));
    }

    pub fn animated_icon(
        &mut self,
        node_id: u64,
        desc: &unbound_widgets::AnimatedIconDesc,
        control: ControlState,
    ) {
        if !self.reduced_motion && !desc.is_continuous_animation() {
            self.widget(unbound_widgets::emit_animated_icon(node_id, desc, control));
            return;
        }
        let mut resolved = desc.clone();
        if self.reduced_motion {
            resolved.reduced_motion = true;
        } else if resolved.is_continuous_animation() {
            self.animation_requested = true;
            let auto_phase = ((self.elapsed_secs.rem_euclid(1.2)) / 1.2) as f32;
            resolved.progress = (resolved.progress + auto_phase).rem_euclid(1.0);
        }
        self.widget(unbound_widgets::emit_animated_icon(
            node_id, &resolved, control,
        ));
    }

    pub fn terminal_view(
        &mut self,
        node_id: u64,
        desc: &unbound_widgets::TerminalViewDesc,
        state: &unbound_widgets::TerminalViewState,
        control: ControlState,
    ) {
        self.push_clip(desc.rect);
        self.emit_widget(node_id, desc, desc.rect, control, state);
        self.pop_clip();
    }

    pub fn code_block(
        &mut self,
        node_id: u64,
        desc: &unbound_widgets::CodeBlockDesc,
        state: &unbound_widgets::CodeBlockState,
        control: ControlState,
    ) {
        self.push_clip(desc.rect);
        self.emit_widget(node_id, desc, desc.rect, control, state);
        self.pop_clip();
    }

    pub fn text_ctx(&mut self) -> TextCtx<'_> {
        self.text.text_ctx(self.scale)
    }

    pub fn text_system_mut(&mut self) -> &mut TextSystem {
        match &mut self.text {
            CanvasText::System(sys) => sys,
            CanvasText::Shared { .. } => {
                panic!(
                    "UiCanvas::text_system_mut requires UiCanvas::new(&mut TextSystem, ...); use shape_line/text_ctx with shared atlases"
                )
            }
        }
    }

    #[must_use]
    pub fn try_text_system_mut(&mut self) -> Option<&mut TextSystem> {
        match &mut self.text {
            CanvasText::System(sys) => Some(sys),
            CanvasText::Shared { .. } => None,
        }
    }

    pub fn shape_line(
        &mut self,
        text: &str,
        origin: Vec2,
        font_size: f32,
        scale: f32,
    ) -> Vec<GlyphQuad> {
        self.text.shape_line(text, origin, font_size, scale)
    }

    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_widgets::ControlState;
    use unbound_widgets::title_bar_widget::{
        TitleBarWidgetDesc, emit_title_bar_widget_with_shaper,
    };

    #[test]
    fn canvas_renders_text_images_clips_and_widgets_without_gpu() {
        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);
        let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
        canvas.rect(Rect::new(0.0, 0.0, 800.0, 600.0), 0.0, Token::SURFACE);
        canvas.push_clip(Rect::new(10.0, 40.0, 780.0, 540.0));
        canvas.image(Rect::new(20.0, 50.0, 64.0, 64.0), 48, 8.0, 0.8);
        canvas.text(
            Vec2::new(100.0, 50.0),
            "Hello Unbound",
            14.0,
            Token::TEXT_PRIMARY,
        );
        canvas.pop_clip();

        let title_desc = TitleBarWidgetDesc::new(Rect::new(0.0, 0.0, 800.0, 36.0), "App", "Sub");
        let output = emit_title_bar_widget_with_shaper(
            1,
            &title_desc,
            ControlState::default(),
            |s, pos, sz| canvas.text_system_mut().shape_line(s, pos, sz, 1.0),
        );
        canvas.widget(output);

        assert!(!canvas.primitives.is_empty());
        assert_eq!(canvas.clips.len(), 1);
        assert!(!canvas.payloads.is_empty());
        assert!(!text.take_updates().is_empty());
    }

    #[test]
    fn widget_merges_local_clips_and_remaps_clip_indices() {
        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);
        let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
        canvas.push_clip(Rect::new(0.0, 0.0, 800.0, 600.0));

        let mut output = WidgetOutput::default();
        let local_clip = output.push_clip(GpuClipNode::from_aabb([10.0, 20.0, 260.0, 500.0]));
        let mut clipped_prim = surface(Rect::new(16.0, 40.0, 200.0, 36.0), 4.0, Token::SURFACE, 1);
        clipped_prim.clip_idx = local_clip;
        output.primitives.push(clipped_prim);

        let unclipped_prim = surface(Rect::new(16.0, 540.0, 200.0, 36.0), 4.0, Token::SURFACE, 1);
        output.primitives.push(unclipped_prim);

        canvas.widget(output);
        canvas.pop_clip();

        canvas.push_clip(Rect::new(300.0, 0.0, 500.0, 600.0));

        assert_eq!(canvas.clips.len(), 3);
        assert_eq!(canvas.primitives[0].clip_idx, 1);
        assert_eq!(canvas.clips[1].aabb_clip, [10.0, 20.0, 260.0, 500.0]);
        assert_eq!(canvas.primitives[1].clip_idx, 0);
    }

    #[test]
    fn widget_resolves_deferred_icons_into_shared_atlas_with_clip_remapping() {
        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);
        let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.5);
        canvas.push_clip(Rect::new(0.0, 0.0, 400.0, 300.0));

        let mut output = WidgetOutput::default();
        let local_clip = output.push_clip(GpuClipNode::from_aabb([10.0, 10.0, 120.0, 120.0]));
        output.icons.push(
            unbound_widgets::IconDrawCommand::centered(
                IconSource::fluent(unbound_icons::FluentIcon::Settings),
                Rect::new(16.0, 16.0, 24.0, 24.0),
                16.0,
                IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(2),
            )
            .with_clip(local_clip),
        );

        canvas.widget(output);
        canvas.pop_clip();

        assert_eq!(canvas.primitives.len(), 1);
        assert_eq!(canvas.primitives[0].clip_idx, 1);
        assert_eq!(icon_atlas.stats().rasterizations, 1);
    }

    #[test]
    fn canvas_icon_and_widget_publish_pending_uploads_to_shared_atlas_without_private_atlas() {
        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.25);
            canvas.icon(
                Rect::new(8.0, 8.0, 16.0, 16.0),
                &IconSource::fluent(unbound_icons::FluentIcon::Refresh),
                Token::TEXT_PRIMARY,
            );

            let mut output = WidgetOutput::default();
            output
                .icons
                .push(unbound_widgets::IconDrawCommand::centered(
                    IconSource::fluent(unbound_icons::FluentIcon::Search),
                    Rect::new(32.0, 8.0, 24.0, 24.0),
                    16.0,
                    IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(1),
                ));
            canvas.widget(output);

            assert_eq!(canvas.primitives.len(), 2);
        }

        let uploads = icon_atlas.take_pending_uploads();
        assert!(
            uploads.len() >= 2,
            "shared IconAtlas must receive pending uploads from both UiCanvas::icon and UiCanvas::widget (got {})",
            uploads.len()
        );
        assert!(
            uploads.iter().all(|u| !u.data.is_empty()),
            "every pending icon upload must carry non-empty rasterized pixel data"
        );
    }
}

#[cfg(test)]
mod semantic_region_tests {
    use super::*;
    use unbound_app::prelude::Role;
    use unbound_app::{SemanticRegion, SemanticRegionSpace};

    #[test]
    fn widget_ingests_overlay_surface_primitives_and_acrylic_backdrop() {
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        let desc = unbound_widgets::ScaleOsdDesc::new(Rect::new(0.0, 0.0, 800.0, 600.0), 1.25)
            .with_visible(true)
            .with_opacity(1.0);
        let out = unbound_widgets::emit_scale_osd(
            unbound_app::MANAGED_SCALE_OSD_KEY,
            &desc,
            ControlState::default(),
            &[],
        );
        canvas.widget(out);
        assert!(
            canvas.primitives.len() >= 5,
            "UiCanvas::widget must ingest OverlaySurface primitives from emit_scale_osd"
        );
        assert_eq!(
            canvas.backdrops().len(),
            1,
            "UiCanvas::widget must preserve OverlaySurface BackdropRequest"
        );
        assert_eq!(
            canvas.backdrops()[0].node,
            unbound_app::MANAGED_SCALE_OSD_KEY
        );
    }

    #[test]
    fn ui_canvas_registers_semantic_regions_without_emitting_gpu_primitives() {
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        canvas.register_semantic_region(
            SemanticRegion::new(
                501,
                Role::Document,
                "Canvas Region",
                Rect::new(4.0, 8.0, 200.0, 120.0),
            )
            .with_space(SemanticRegionSpace::Viewport)
            .with_z_index(5)
            .with_tag("custom-drawn"),
        );
        assert!(canvas.primitives.is_empty());
        assert_eq!(canvas.semantic_regions().len(), 1);
        assert_eq!(canvas.semantic_regions()[0].key, 501);
        assert_eq!(canvas.semantic_regions()[0].z_index, 5);
        assert_eq!(canvas.semantic_regions()[0].tags, vec!["custom-drawn"]);
    }

    #[test]
    fn ui_canvas_high_contrast_downgrades_fluent_color_in_icon_and_widget_paths() {
        use unbound_icons::FluentColorIcon;
        use unbound_widgets::{IconDrawCommand, WidgetIcon};

        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        let mut normal_canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        normal_canvas.icon_with_options(
            Rect::new(0.0, 0.0, 20.0, 20.0),
            &IconSource::FluentColor(FluentColorIcon::Appearance),
            IconRenderOptions::new(Token::TEXT_PRIMARY),
        );
        assert!(
            normal_canvas
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image),
            "normal UiCanvas must emit PrimType::Image for FluentColorIcon"
        );

        let mut widget_out = WidgetOutput::default();
        widget_out.icons.push(IconDrawCommand::centered(
            IconSource::FluentColor(FluentColorIcon::Network),
            Rect::new(0.0, 0.0, 20.0, 20.0),
            16.0,
            IconRenderOptions::new(Token::TEXT_PRIMARY),
        ));
        let mut normal_widget_canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        normal_widget_canvas.widget(widget_out.clone());
        assert!(
            normal_widget_canvas
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image),
            "normal UiCanvas::widget must emit PrimType::Image for FluentColorIcon"
        );

        let mut hc_canvas = UiCanvas::new(&mut text, &mut atlas, 1.0).with_high_contrast(true);
        hc_canvas.icon_with_options(
            Rect::new(0.0, 0.0, 20.0, 20.0),
            &IconSource::FluentColor(FluentColorIcon::Appearance),
            IconRenderOptions::new(Token::TEXT_PRIMARY),
        );
        assert!(
            hc_canvas
                .primitives
                .iter()
                .all(|p| p.prim_type() == PrimType::Glyph),
            "high-contrast UiCanvas must downgrade FluentColorIcon to PrimType::Glyph"
        );
        assert!(
            hc_canvas
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == Token::TEXT_PRIMARY.index() as u32)
        );

        let mut hc_widget_canvas =
            UiCanvas::new(&mut text, &mut atlas, 1.0).with_high_contrast(true);
        let _ = WidgetIcon::fluent_color(FluentColorIcon::Network);
        hc_widget_canvas.widget(widget_out);
        assert!(
            hc_widget_canvas
                .primitives
                .iter()
                .all(|p| p.prim_type() == PrimType::Glyph),
            "high-contrast UiCanvas::widget must downgrade FluentColorIcon to PrimType::Glyph"
        );
    }
}

#[cfg(test)]
mod animation_keepalive_tests {
    use unbound_gpu::data::{BlendMode, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
    use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, IconAtlas, IconSource};
    use unbound_math::{Rect, Vec2};
    use unbound_theme::Token;
    use unbound_widgets::primitive::surface;
    use unbound_widgets::{
        AnimatedIconDesc, ControlState, ProgressDesc, SpinnerDesc, WidgetOutput,
    };

    use crate::canvas::UiCanvas;
    use crate::desktop::{AppContext, UnboundApp};
    use crate::text::{GlyphCache, TextEngine, TextSystem};

    #[test]
    fn canvas_auto_requests_animation_for_spinning_widgets_and_stops_on_reduced_motion() {
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);

        let mut c1 = UiCanvas::new(&mut text, &mut atlas, 1.0).with_animation_context(0.3, false);
        c1.spinner(&SpinnerDesc::spinning(rect), ControlState::default());
        assert!(c1.animation_requested());

        let mut c2 = UiCanvas::new(&mut text, &mut atlas, 1.0).with_animation_context(0.3, false);
        c2.progress(&ProgressDesc::new(Rect::new(0.0, 0.0, 120.0, 6.0)).indeterminate());
        assert!(c2.animation_requested());

        let mut c3 = UiCanvas::new(&mut text, &mut atlas, 1.0).with_animation_context(0.3, false);
        c3.animated_icon(
            1,
            &AnimatedIconDesc::new(rect).with_preset(AnimatedIconPreset::SyncSpin),
            ControlState::default(),
        );
        assert!(c3.animation_requested());

        let mut c4 = UiCanvas::new(&mut text, &mut atlas, 1.0).with_animation_context(0.3, false);
        c4.icon(
            rect,
            &IconSource::Animated(AnimatedIconSource::new(
                AnimatedIconPreset::RefreshSpin,
                0.0,
            )),
            Token::PRIMARY,
        );
        assert!(c4.animation_requested());

        let mut r1 = UiCanvas::new(&mut text, &mut atlas, 1.0).with_animation_context(0.3, true);
        r1.spinner(&SpinnerDesc::spinning(rect), ControlState::default());
        r1.progress(&ProgressDesc::new(Rect::new(0.0, 0.0, 120.0, 6.0)).indeterminate());
        r1.animated_icon(
            2,
            &AnimatedIconDesc::new(rect).with_preset(AnimatedIconPreset::SyncSpin),
            ControlState::default(),
        );
        r1.icon(
            rect,
            &IconSource::Animated(AnimatedIconSource::new(AnimatedIconPreset::SyncSpin, 0.0)),
            Token::PRIMARY,
        );
        assert!(!r1.animation_requested());
    }

    struct DrawKeepaliveApp;

    impl UnboundApp for DrawKeepaliveApp {
        fn title(&self) -> &str {
            "Keepalive"
        }

        fn draw(&mut self, ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {
            ctx.request_animation_frame();
        }
    }

    #[test]
    fn facade_draw_can_request_animation_frame_with_shared_app_context() {
        let mut app = DrawKeepaliveApp;
        let ctx = AppContext::new(Vec2::new(800.0, 600.0));
        assert!(!ctx.is_animation_requested());
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        app.draw(&ctx, &mut canvas);
        assert!(ctx.is_animation_requested());
    }

    #[test]
    fn canvas_skeleton_and_loading_placeholder_share_global_phase_and_respect_reduced_motion() {
        use std::time::Duration;
        use unbound_app::{
            LoadingGateState, LoadingPlaceholder, LoadingTierPolicy, MotionPolicy, SKELETON_PERIOD,
            SkeletonDesc,
        };
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let rect = Rect::new(0.0, 0.0, 240.0, 120.0);

        let mut c1 = UiCanvas::new(&mut text, &mut atlas, 1.0)
            .with_animation_context(f64::from(SKELETON_PERIOD) * 0.25, false);
        assert!((c1.shimmer_phase() - 0.25).abs() < 1e-4);
        c1.skeleton(rect, SkeletonDesc::new(Rect::ZERO).animated());
        assert!(c1.animation_requested());
        assert_eq!(c1.primitives.len(), 1);
        assert_eq!(c1.payloads.len(), 1);

        let mut c2 = UiCanvas::new(&mut text, &mut atlas, 1.0).with_animation_context(0.4, true);
        assert_eq!(c2.shimmer_phase(), 0.0);
        c2.skeleton(rect, SkeletonDesc::new(Rect::ZERO).animated());
        assert!(!c2.animation_requested());
        assert_eq!(c2.primitives.len(), 1);
        assert!(c2.payloads.is_empty());

        let policy = LoadingTierPolicy::tiered_spinner_to_skeleton(
            200,
            600,
            unbound_widgets::SkeletonPreset::list(3),
        );
        let mut gate = LoadingGateState::loading_with_tier_policy(&policy);
        let mut c3 = UiCanvas::new(&mut text, &mut atlas, 1.0).with_animation_context(0.1, false);
        c3.loading_placeholder(rect, LoadingPlaceholder::new(Rect::ZERO), &policy, &gate);
        assert!(!c3.animation_requested());
        assert_eq!(c3.discrete_wake_in(), Some(Duration::from_millis(200)));
        assert!(c3.primitives.is_empty());

        let _ = gate.tick(0.25, MotionPolicy::normal());
        let mut c4 = UiCanvas::new(&mut text, &mut atlas, 1.0).with_animation_context(0.25, false);
        c4.loading_placeholder(rect, LoadingPlaceholder::new(Rect::ZERO), &policy, &gate);
        assert!(c4.animation_requested());
        assert!(!c4.primitives.is_empty());
    }

    #[test]
    fn canvas_apply_corner_to_clip_node_resets_rounded_clip_to_sentinel_when_zeroed() {
        use super::{CornerContext, GpuClipNode, f16};
        use unbound_theme::{CornerPreset, CornerRadiusScale, CornerSettings};

        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let zero_modes = [
            CornerContext::new(CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: CornerRadiusScale::Standard,
                ..CornerSettings::default()
            }),
            CornerContext::new(CornerSettings {
                radius_scale: CornerRadiusScale::None,
                ..CornerSettings::default()
            }),
        ];

        for corner in zero_modes {
            let canvas = UiCanvas::new(&mut text, &mut atlas, 1.0).with_corner_context(corner);
            let mut clip = GpuClipNode::from_aabb([10.0, 20.0, 210.0, 140.0]);
            clip.rounded_clip_0 = [110.0, 80.0, 100.0, 60.0];
            clip.radii_0 = f16::pack_radii([6.0; 4]);
            clip.rounded_clip_1 = [110.0, 80.0, 80.0, 40.0];
            clip.radii_1 = f16::pack_radii([4.0; 4]);

            canvas.apply_corner_to_clip_node(&mut clip);
            assert_eq!(clip.radii_0, [0; 4]);
            assert_eq!(clip.radii_1, [0; 4]);
            assert_eq!(clip.rounded_clip_0, UiCanvas::NOOP_ROUNDED_CLIP);
            assert_eq!(clip.rounded_clip_1, UiCanvas::NOOP_ROUNDED_CLIP);
        }
    }

    #[test]
    fn canvas_push_rounded_clip_keeps_sentinel_when_radius_non_positive_or_sharp() {
        use super::CornerContext;
        use unbound_theme::{CornerPreset, CornerRadiusScale, CornerSettings};

        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let rect = Rect::new(12.0, 24.0, 200.0, 80.0);

        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        canvas.push_rounded_clip_with_corner_n(rect, 0.0, 2.0);
        canvas.push_rounded_clip_with_corner_n(rect, -4.0, 2.0);
        canvas.push_rounded_clip_with_corner_n(rect, 8.0, 2.0);
        assert_eq!(canvas.clips[0].radii_0, [0; 4]);
        assert_eq!(canvas.clips[0].rounded_clip_0, UiCanvas::NOOP_ROUNDED_CLIP);
        assert_eq!(canvas.clips[1].radii_0, [0; 4]);
        assert_eq!(canvas.clips[1].rounded_clip_0, UiCanvas::NOOP_ROUNDED_CLIP);
        assert_ne!(canvas.clips[2].radii_0, [0; 4]);
        assert_eq!(canvas.clips[2].rounded_clip_0, [112.0, 64.0, 100.0, 40.0]);

        let zero_modes = [
            CornerContext::new(CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: CornerRadiusScale::Standard,
                ..CornerSettings::default()
            }),
            CornerContext::new(CornerSettings {
                radius_scale: CornerRadiusScale::None,
                ..CornerSettings::default()
            }),
        ];
        for corner in zero_modes {
            let mut sharp_canvas =
                UiCanvas::new(&mut text, &mut atlas, 1.0).with_corner_context(corner);
            sharp_canvas.push_rounded_clip(rect, 8.0);
            assert_eq!(sharp_canvas.clips[0].radii_0, [0; 4]);
            assert_eq!(
                sharp_canvas.clips[0].rounded_clip_0,
                UiCanvas::NOOP_ROUNDED_CLIP
            );
        }
    }

    #[test]
    fn canvas_push_rounded_clip_handles_f16_underflow_and_preserves_8px_in_css_round() {
        use super::{CornerContext, f16};
        use unbound_theme::{CornerPreset, CornerRadiusScale, CornerSettings};

        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let rect = Rect::new(16.0, 32.0, 240.0, 96.0);

        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        canvas.push_rounded_clip_with_corner_n(rect, 1.0e-9, 2.0);
        assert_eq!(canvas.clips[0].radii_0, [0; 4]);
        assert_eq!(canvas.clips[0].rounded_clip_0, UiCanvas::NOOP_ROUNDED_CLIP);

        let mut round_canvas = UiCanvas::new(&mut text, &mut atlas, 1.0).with_corner_context(
            CornerContext::new(CornerSettings {
                preset: CornerPreset::CssRound,
                radius_scale: CornerRadiusScale::Standard,
                ..CornerSettings::default()
            }),
        );
        round_canvas.push_rounded_clip(rect, 8.0);
        assert_eq!(round_canvas.clips[0].radii_0, f16::pack_radii([8.0; 4]));
        assert_eq!(round_canvas.clips[0].rounded_clip_0, rect.to_center_half());
    }

    #[test]
    fn canvas_apply_corner_to_clip_node_normalizes_zero_radii_finite_slots() {
        use super::{CornerContext, GpuClipNode};
        use unbound_theme::{CornerPreset, CornerRadiusScale, CornerSettings};

        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let finite_0 = [100.0, 60.0, 80.0, 40.0];
        let finite_1 = [110.0, 70.0, 60.0, 30.0];

        let canvas = UiCanvas::new(&mut text, &mut atlas, 1.0).with_corner_context(
            CornerContext::new(CornerSettings {
                preset: CornerPreset::CssRound,
                radius_scale: CornerRadiusScale::Standard,
                ..CornerSettings::default()
            }),
        );
        let mut clip = GpuClipNode::from_aabb([20.0, 20.0, 180.0, 100.0]);
        clip.rounded_clip_0 = finite_0;
        clip.rounded_clip_1 = finite_1;
        canvas.apply_corner_to_clip_node(&mut clip);
        assert_eq!(clip.rounded_clip_0, UiCanvas::NOOP_ROUNDED_CLIP);
        assert_eq!(clip.rounded_clip_1, UiCanvas::NOOP_ROUNDED_CLIP);

        let mut exempt = GpuClipNode::from_aabb([20.0, 20.0, 180.0, 100.0]).with_corner_exempt();
        exempt.rounded_clip_0 = finite_0;
        exempt.rounded_clip_1 = finite_1;
        canvas.apply_corner_to_clip_node(&mut exempt);
        assert_eq!(exempt.rounded_clip_0, finite_0);
        assert_eq!(exempt.rounded_clip_1, finite_1);
    }

    #[test]
    fn canvas_with_opaque_surface_supports_nesting_and_preserves_flag_for_mixed_direct_rgba() {
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        let flag_bit = PrimFlags::OPAQUE_SURFACE.bits();
        let has_opaque_flag = |prim: &GpuPrimitiveInstance| {
            (((prim.prim_type_and_flags >> 16) as u16) & flag_bit) != 0
        };

        assert!(!canvas.in_opaque_surface_scope());
        canvas.rect(Rect::new(0.0, 0.0, 100.0, 40.0), 4.0, Token::SURFACE);
        assert!(!has_opaque_flag(&canvas.primitives[0]));

        canvas.with_opaque_surface(|c| {
            assert!(c.in_opaque_surface_scope());
            c.rect(Rect::new(0.0, 44.0, 100.0, 40.0), 4.0, Token::CARD_BG);
            c.with_opaque_surface(|inner| {
                assert!(inner.in_opaque_surface_scope());
                inner.outlined(
                    Rect::new(0.0, 88.0, 100.0, 40.0),
                    4.0,
                    Token::CONTROL_FILL,
                    Token::CONTROL_STROKE,
                    1.0,
                );

                let mut direct_fill =
                    surface(Rect::new(0.0, 132.0, 40.0, 20.0), 0.0, Token::NONE, 20);
                direct_fill.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                    PrimType::RoundedRect,
                    BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits(),
                );
                let mut direct_border =
                    surface(Rect::new(44.0, 132.0, 40.0, 20.0), 0.0, Token::NONE, 21);
                direct_border.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                    PrimType::RoundedRect,
                    BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Border, PrimFlags::DIRECT_RGBA_BORDER).bits(),
                );
                let mut out = WidgetOutput::default();
                out.primitives.push(direct_fill);
                out.primitives.push(direct_border);
                inner.widget(out);
            });
            assert!(c.in_opaque_surface_scope());
            c.rect(Rect::new(0.0, 160.0, 100.0, 40.0), 4.0, Token::SURFACE);
        });

        assert!(!canvas.in_opaque_surface_scope());
        canvas.rect(Rect::new(0.0, 204.0, 100.0, 40.0), 4.0, Token::SURFACE);

        assert!(!has_opaque_flag(&canvas.primitives[0]));
        assert!(has_opaque_flag(&canvas.primitives[1]));
        assert!(has_opaque_flag(&canvas.primitives[2]));
        assert!(has_opaque_flag(&canvas.primitives[3]));
        assert!(has_opaque_flag(&canvas.primitives[4]));
        assert!(has_opaque_flag(&canvas.primitives[5]));
        assert!(!has_opaque_flag(&canvas.primitives[6]));
    }

    #[test]
    fn canvas_with_opaque_surface_restores_depth_on_panic() {
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);
        let flag_bit = PrimFlags::OPAQUE_SURFACE.bits();

        let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            canvas.with_opaque_surface(|c| {
                assert!(c.in_opaque_surface_scope());
                c.rect(Rect::new(0.0, 0.0, 20.0, 20.0), 0.0, Token::SURFACE);
                panic!("simulated failure inside opaque surface scope");
            });
        }));
        assert!(panic_res.is_err());
        assert!(!canvas.in_opaque_surface_scope());

        canvas.rect(Rect::new(0.0, 24.0, 20.0, 20.0), 0.0, Token::SURFACE);
        assert_ne!(
            ((canvas.primitives[0].prim_type_and_flags >> 16) as u16) & flag_bit,
            0
        );
        assert_eq!(
            ((canvas.primitives[1].prim_type_and_flags >> 16) as u16) & flag_bit,
            0
        );
    }

    #[test]
    fn ui_canvas_concentric_container_stack_and_radii_overloads() {
        use super::{CornerContext, f16};
        use unbound_theme::{CornerPreset, CornerRadiusScale, CornerSettings};

        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let corner_ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 3.0,
        });
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0).with_corner_context(corner_ctx);

        let outer = Rect::new(0.0, 0.0, 200.0, 100.0);
        let child = Rect::new(3.0, 3.0, 194.0, 28.0);

        canvas.push_rounded_clip_radii(outer, [8.0, 6.0, 4.0, 2.0]);
        assert_eq!(
            f16::unpack_radii(canvas.clips[0].radii_0),
            [12.0, 9.0, 6.0, 3.0]
        );

        let scope = canvas.push_container_corner(outer, [8.0; 4]);
        assert_eq!(scope.scaled_radii, [12.0; 4]);
        canvas.pop_clip();
        assert_eq!(canvas.current_container_corner(), Some(scope));

        canvas.concentric_rect(child, [4.0; 4], Token::ACCENT);
        let prim = canvas.primitives[0];
        assert!(!prim.is_corner_exempt());
        assert_eq!(f16::unpack_radii(prim.corner_radii), [9.0, 9.0, 6.0, 6.0]);
        assert!((prim.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);

        {
            let mut guard = canvas.container_corner_guard(child, [4.0; 4]);
            guard.rect_radii(child, [2.0, 4.0, 6.0, 8.0], Token::ACCENT);
            let rect_prim = guard.primitives[1];
            assert_eq!(
                f16::unpack_radii(rect_prim.corner_radii),
                [3.0, 6.0, 9.0, 12.0]
            );
        }
        assert_eq!(canvas.current_container_corner(), Some(scope));
        assert_eq!(canvas.pop_container_corner(), Some(scope));
        assert_eq!(canvas.current_container_corner(), None);
    }

    #[test]
    fn text_arena_records_untruncated_elided_and_skips_zero_alpha_or_empty() {
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);

        let full = "A very long untruncated status description that overflows the box";
        let narrow = Rect::new(10.0, 20.0, 48.0, 24.0);
        canvas.text_elided(narrow, full, 14.0, Token::TEXT_PRIMARY);
        canvas.text_elided_alpha(
            Rect::new(10.0, 50.0, 120.0, 24.0),
            "Hidden text",
            14.0,
            Token::TEXT_PRIMARY,
            0.0,
        );
        canvas.text(Vec2::new(10.0, 90.0), "", 14.0, Token::TEXT_PRIMARY);

        assert_eq!(canvas.text_spans().len(), 1);
        assert_eq!(canvas.text_arena(), full);
        assert_eq!(
            canvas.text_hit_test(Vec2::new(20.0, 30.0)),
            Some(full),
            "elided text hit-test must return full untruncated content"
        );
        assert_eq!(
            canvas.text_hit_test(Vec2::new(20.0, 60.0)),
            None,
            "zero-opacity text must be skipped"
        );
    }

    #[test]
    fn text_arena_clear_and_reuse_preserves_capacity() {
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);

        canvas.text_elided(
            Rect::new(0.0, 0.0, 200.0, 24.0),
            "Frame one payload text",
            14.0,
            Token::TEXT_PRIMARY,
        );
        let (arena_buf, spans_buf) = canvas.take_text_arena_bufs();
        let arena_cap = arena_buf.capacity();
        let spans_cap = spans_buf.capacity();
        assert!(arena_cap >= "Frame one payload text".len());
        assert!(spans_cap >= 1);

        let mut next_canvas =
            UiCanvas::new(&mut text, &mut atlas, 1.0).with_text_arena_bufs(arena_buf, spans_buf);
        assert!(next_canvas.text_arena().is_empty());
        assert!(next_canvas.text_spans().is_empty());
        next_canvas.text_elided(
            Rect::new(0.0, 0.0, 200.0, 24.0),
            "Frame two",
            14.0,
            Token::TEXT_PRIMARY,
        );
        let (reused_arena, reused_spans) = next_canvas.take_text_arena_bufs();
        assert_eq!(reused_arena, "Frame two");
        assert!(reused_arena.capacity() >= arena_cap);
        assert!(reused_spans.capacity() >= spans_cap);
    }

    #[test]
    fn text_arena_hit_test_respects_clip_and_z_order() {
        let mut text = TextSystem::new();
        let mut atlas = IconAtlas::new();
        let mut canvas = UiCanvas::new(&mut text, &mut atlas, 1.0);

        let shared_rect = Rect::new(10.0, 10.0, 160.0, 28.0);
        canvas.text_elided(shared_rect, "Back label", 14.0, Token::TEXT_PRIMARY);
        canvas.text_elided(shared_rect, "Front label", 14.0, Token::TEXT_PRIMARY);
        assert_eq!(
            canvas.text_hit_test(Vec2::new(40.0, 20.0)),
            Some("Front label"),
            "higher z span must win"
        );

        canvas.push_clip(Rect::new(0.0, 100.0, 100.0, 30.0));
        canvas.text_elided(
            Rect::new(0.0, 150.0, 100.0, 24.0),
            "Clipped out",
            14.0,
            Token::TEXT_PRIMARY,
        );
        canvas.pop_clip();
        assert_eq!(
            canvas.text_hit_test(Vec2::new(20.0, 160.0)),
            None,
            "clipped-out text must not match hit test"
        );
    }

    #[test]
    fn canvas_with_shared_atlases_writes_glyphs_and_icons_to_shared_caches() {
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut icon_atlas = IconAtlas::new();
        cache.begin_frame(1);
        icon_atlas.begin_frame(1);

        {
            let mut canvas =
                UiCanvas::with_shared_atlases(&mut engine, &mut cache, 1, &mut icon_atlas, 1.0);
            assert!(canvas.try_text_system_mut().is_none());
            canvas.text(Vec2::new(12.0, 24.0), "Shared", 14.0, Token::TEXT_PRIMARY);
            canvas.icon(
                Rect::new(12.0, 48.0, 20.0, 20.0),
                &IconSource::fluent(unbound_icons::FluentIcon::Settings),
                Token::TEXT_PRIMARY,
            );
        }

        assert!(
            !cache.take_updates().is_empty(),
            "shared GlyphCache must receive glyph upload updates"
        );
        assert!(
            !icon_atlas.take_pending_uploads().is_empty(),
            "shared IconAtlas must receive monochrome icon upload updates"
        );
    }
}
