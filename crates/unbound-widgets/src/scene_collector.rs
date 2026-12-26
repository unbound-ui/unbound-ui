use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{A11yNode, Semantics};
use unbound_gpu::data::{
    CLIP_NONE, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimType,
    TRANSFORM_ANIMATED_BIT, TRANSFORM_INDEX_MASK,
};
use unbound_gpu::{NOOP_ROUNDED_CLIP, is_finite_rounded_clip};
use unbound_headless::driver::{ClickReport, TestApp};
use unbound_input::{
    ClipRect, FocusId, FocusNode, FocusScope, FocusTree, FocusVisualPolicy, HitRegion,
    PointerEvent, ScopeId, TabNavigationMode, TextInputMode,
};
use unbound_math::{Rect, Vec2, f16, f16_to_f32, f32_to_f16, project_rounded_radii};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_world::{NodeId, UiWorld};

use crate::{
    BackdropRequest, CanvasTileDraw, ClipKind, ControlState, CornerContext, DEFAULT_VIEWPORT,
    FOCUS_ADORNER_INNER_STROKE_WIDTH, FOCUS_ADORNER_OUTER_STROKE_WIDTH, FocusEmit, FocusVisualSpec,
    IconDrawCommand, OutlineMetrics, OutlineSettings, OutsetOutlineSpec, OverlayMotionKind,
    ScrollableArea, SurfaceChrome, SurfaceContext, SurfaceRole, SurfaceStyle, ThemeState,
    TiledImageDesc, WidgetDesc, emit_canvas_tile_layer_in_layer, emit_marquee_overlay,
    emit_tiled_image, primitive,
};

#[derive(Clone, Debug)]
pub struct OverlaySurface {
    pub key: u64,
    pub kind: crate::overlay::OverlayKind,
    pub bounds: Rect,
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub payloads: Vec<GpuPayload>,
    pub clips: Vec<GpuClipNode>,
    pub icons: Vec<IconDrawCommand>,
    pub hits: smallvec::SmallVec<[HitRegion; 8]>,
    pub a11y: smallvec::SmallVec<[(u64, A11yNode); 4]>,
    pub focus_emits: smallvec::SmallVec<[FocusEmit; 4]>,
    pub backdrop: Option<crate::overlay::BackdropRequest>,
    pub surface_chrome: Option<SurfaceChrome>,
    pub clip_to_bounds: bool,
    pub nested_level: u8,
    pub focus_visual: Option<FocusVisualSpec>,
    pub motion: crate::overlay::OverlayMotionKind,
    pub placement: Option<crate::overlay::Placement>,
    pub slide_sample: Option<unbound_anim::PopupSlideSample>,
    pub concentric_prim_fallbacks: smallvec::SmallVec<[(usize, [f32; 4]); 8]>,
}

impl Default for OverlaySurface {
    fn default() -> Self {
        Self {
            key: 0,
            kind: crate::overlay::OverlayKind::Popover,
            bounds: Rect::ZERO,
            primitives: Vec::new(),
            payloads: Vec::new(),
            clips: Vec::new(),
            icons: Vec::new(),
            hits: smallvec::SmallVec::new(),
            a11y: smallvec::SmallVec::new(),
            focus_emits: smallvec::SmallVec::new(),
            backdrop: None,
            surface_chrome: None,
            clip_to_bounds: true,
            nested_level: 0,
            focus_visual: None,
            motion: crate::overlay::OverlayMotionKind::None,
            placement: None,
            slide_sample: None,
            concentric_prim_fallbacks: smallvec::SmallVec::new(),
        }
    }
}

fn synthesize_fallback_focus_node(
    key: u64,
    focusable: bool,
    root_emitted: bool,
    text_input_mode: unbound_input::TextInputMode,
    focus_contract: Option<crate::ergonomics::FocusContract>,
) -> Option<FocusNode> {
    if !focusable || root_emitted {
        return None;
    }
    match focus_contract {
        Some(crate::ergonomics::FocusContract::Decorative) => None,
        Some(crate::ergonomics::FocusContract::LeafAction { activation }) => Some(
            FocusNode::new(FocusId::new(key))
                .with_activation(activation)
                .with_text_input(text_input_mode),
        ),
        _ => Some(FocusNode::new(FocusId::new(key)).with_text_input(text_input_mode)),
    }
}

impl OverlaySurface {
    #[must_use]
    pub fn new(key: u64, kind: crate::overlay::OverlayKind, bounds: Rect) -> Self {
        Self {
            key,
            kind,
            bounds,
            clip_to_bounds: true,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn floating_chrome(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::FloatingChrome, bounds)
    }

    #[must_use]
    pub fn window_overlay(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::WindowOverlay, bounds)
    }

    #[must_use]
    pub fn menu(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Menu, bounds)
    }

    #[must_use]
    pub const fn with_motion(mut self, motion: crate::overlay::OverlayMotionKind) -> Self {
        self.motion = motion;
        self
    }

    #[must_use]
    pub const fn with_placement(mut self, placement: crate::overlay::Placement) -> Self {
        self.placement = Some(placement);
        self
    }

    #[must_use]
    pub const fn with_slide_sample(mut self, sample: unbound_anim::PopupSlideSample) -> Self {
        self.slide_sample = Some(sample);
        self
    }

    #[must_use]
    pub fn popover(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Popover, bounds)
    }

    #[must_use]
    pub fn nested_popover(key: u64, bounds: Rect) -> Self {
        let mut surface = Self::new(key, crate::overlay::OverlayKind::Popover, bounds);
        surface.nested_level = 1;
        surface
    }

    #[must_use]
    pub const fn with_nested_level(mut self, nested_level: u8) -> Self {
        self.nested_level = nested_level;
        self
    }

    #[must_use]
    pub fn modal(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Modal, bounds)
    }

    #[must_use]
    pub fn hover_preview(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::HoverPreview, bounds)
    }

    #[must_use]
    pub fn tooltip(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Tooltip, bounds)
    }

    #[must_use]
    pub fn toast(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Toast, bounds)
    }

    #[must_use]
    pub const fn with_clip_to_bounds(mut self, clip_to_bounds: bool) -> Self {
        self.clip_to_bounds = clip_to_bounds;
        self
    }

    #[must_use]
    pub fn with_backdrop(mut self, backdrop: crate::overlay::BackdropRequest) -> Self {
        self.backdrop = Some(backdrop);
        self
    }

    #[must_use]
    pub fn with_surface_chrome(mut self, chrome: SurfaceChrome) -> Self {
        self.surface_chrome = Some(chrome);
        self
    }

    #[must_use]
    pub const fn with_focus_visual(mut self, spec: FocusVisualSpec) -> Self {
        self.focus_visual = Some(spec);
        self
    }

    pub fn append_child_primitives(&mut self, child: WidgetOutput) {
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        relocate_and_append_primitives(
            &mut self.primitives,
            &mut self.payloads,
            &mut self.clips,
            child.primitives,
            child.payloads,
            child.clips,
        );
        relocate_and_append_icons(&mut self.icons, child.icons, clip_base, 0);
    }

    pub fn append_child_output(&mut self, child_key: u64, child: WidgetOutput) {
        let WidgetOutput {
            primitives,
            payloads,
            clips,
            icons,
            hit,
            sub_hits,
            a11y,
            sub_a11y,
            focusable,
            focus_contract,
            text_input_mode,
            focus_emits,
            focus_visual,
            ..
        } = child;
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        relocate_and_append_primitives(
            &mut self.primitives,
            &mut self.payloads,
            &mut self.clips,
            primitives,
            payloads,
            clips,
        );
        relocate_and_append_icons(&mut self.icons, icons, clip_base, 0);
        if let Some(h) = hit {
            self.hits.push(h);
        }
        self.hits.extend(sub_hits);
        if let Some(node) = a11y {
            self.a11y.push((child_key, node));
        }
        self.a11y.extend(sub_a11y);
        let root_emitted = focus_emits.iter().any(|emit| match emit {
            FocusEmit::BeginScope(scope) => scope.id == ScopeId::from_raw(child_key),
            FocusEmit::Node(node) => node.id == FocusId::new(child_key),
            FocusEmit::EndScope => false,
        });
        if let Some(fallback_node) = synthesize_fallback_focus_node(
            child_key,
            focusable,
            root_emitted,
            text_input_mode,
            focus_contract,
        ) {
            self.focus_emits.push(FocusEmit::Node(fallback_node));
        }
        self.focus_emits.extend(focus_emits);
        if focus_visual.is_some() {
            self.focus_visual = focus_visual;
        }
    }

    #[must_use]
    pub fn from_widget_output(
        key: u64,
        kind: crate::overlay::OverlayKind,
        bounds: Rect,
        mut output: WidgetOutput,
    ) -> Self {
        let min_prim_z = output
            .primitives
            .iter()
            .map(GpuPrimitiveInstance::depth_u16)
            .chain(output.icons.iter().map(|cmd| cmd.options.z))
            .min()
            .unwrap_or(0);
        for prim in &mut output.primitives {
            let rel_z = prim.depth_u16().saturating_sub(min_prim_z);
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(rel_z, prim.opacity());
        }
        for cmd in &mut output.icons {
            cmd.options.z = cmd.options.z.saturating_sub(min_prim_z);
        }
        let mut hits = smallvec::SmallVec::with_capacity(
            output.sub_hits.len() + usize::from(output.hit.is_some()),
        );
        if let Some(mut hit) = output.hit {
            hit.z = hit.z.saturating_sub(u32::from(min_prim_z));
            hits.push(hit);
        }
        for mut sub_hit in output.sub_hits {
            sub_hit.z = sub_hit.z.saturating_sub(u32::from(min_prim_z));
            hits.push(sub_hit);
        }
        let mut a11y = smallvec::SmallVec::with_capacity(
            output.sub_a11y.len() + usize::from(output.a11y.is_some()),
        );
        if let Some(node) = output.a11y {
            a11y.push((key, node));
        }
        a11y.extend(output.sub_a11y);
        let mut focus_emits = smallvec::SmallVec::new();
        let root_emitted = output.focus_emits.iter().any(|emit| match emit {
            FocusEmit::BeginScope(scope) => scope.id == ScopeId::from_raw(key),
            FocusEmit::Node(node) => node.id == FocusId::new(key),
            FocusEmit::EndScope => false,
        });
        if let Some(fallback_node) = synthesize_fallback_focus_node(
            key,
            output.focusable,
            root_emitted,
            output.text_input_mode,
            output.focus_contract,
        ) {
            focus_emits.push(FocusEmit::Node(fallback_node));
        }
        focus_emits.extend(output.focus_emits);
        Self {
            key,
            kind,
            bounds,
            primitives: output.primitives,
            payloads: output.payloads,
            clips: output.clips,
            icons: output.icons,
            hits,
            a11y,
            focus_emits,
            backdrop: None,
            surface_chrome: None,
            clip_to_bounds: true,
            nested_level: 0,
            focus_visual: output.focus_visual,
            motion: OverlayMotionKind::None,
            placement: None,
            slide_sample: None,
            concentric_prim_fallbacks: output.concentric_prim_fallbacks,
        }
    }

    pub fn push_concentric_primitive(
        &mut self,
        prim: GpuPrimitiveInstance,
        fallback_base_radii: [f32; 4],
    ) -> usize {
        let idx = self.primitives.len();
        self.primitives.push(prim);
        self.concentric_prim_fallbacks
            .push((idx, fallback_base_radii));
        idx
    }

    pub fn mark_concentric_primitive(&mut self, prim_idx: usize, fallback_base_radii: [f32; 4]) {
        self.concentric_prim_fallbacks
            .push((prim_idx, fallback_base_radii));
    }

    pub fn with_sub_control(
        &mut self,
        sub_key: u64,
        hit: HitRegion,
        a11y: A11yNode,
        focusable: bool,
    ) -> &mut Self {
        self.hits.push(hit);
        self.a11y.push((sub_key, a11y));
        if focusable {
            self.focus_emits
                .push(FocusEmit::Node(FocusNode::new(FocusId::new(sub_key))));
        }
        self
    }

    pub fn push_focus_node(&mut self, node: FocusNode) -> &mut Self {
        self.focus_emits.push(FocusEmit::Node(node));
        self
    }

    pub fn begin_focus_scope(&mut self, scope: FocusScope) -> &mut Self {
        self.focus_emits.push(FocusEmit::BeginScope(scope));
        self
    }

    pub fn end_focus_scope(&mut self) -> &mut Self {
        self.focus_emits.push(FocusEmit::EndScope);
        self
    }
}

#[derive(Clone, Debug)]
pub struct WidgetOutput {
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub payloads: Vec<GpuPayload>,
    pub clips: Vec<GpuClipNode>,
    pub transforms: Vec<GpuTransform>,
    pub pass_layer: PassLayer,
    pub hit: Option<HitRegion>,
    pub sub_hits: smallvec::SmallVec<[HitRegion; 4]>,
    pub scroll_areas: smallvec::SmallVec<[ScrollableArea; 1]>,
    pub a11y: Option<A11yNode>,
    pub sub_a11y: smallvec::SmallVec<[(u64, A11yNode); 4]>,
    pub focusable: bool,
    pub focus_contract: Option<crate::ergonomics::FocusContract>,
    pub text_input_mode: TextInputMode,
    pub focus_emits: smallvec::SmallVec<[FocusEmit; 4]>,
    pub focus_visual: Option<FocusVisualSpec>,
    pub overlays: smallvec::SmallVec<[OverlaySurface; 1]>,
    pub icons: Vec<IconDrawCommand>,
    pub surfaces: smallvec::SmallVec<[SurfaceChrome; 1]>,
    pub inspector_params: Vec<unbound_gpu::GpuInspectorParams>,
    pub outset_outlines: Vec<OutsetOutlineSpec>,
    pub concentric_prim_fallbacks: smallvec::SmallVec<[(usize, [f32; 4]); 8]>,
    pub concentric_outer: Option<(Rect, [f32; 4])>,
}

impl Default for WidgetOutput {
    fn default() -> Self {
        Self {
            primitives: Vec::new(),
            payloads: Vec::new(),
            clips: Vec::new(),
            transforms: Vec::new(),
            pass_layer: PassLayer::Ui,
            hit: None,
            sub_hits: smallvec::SmallVec::new(),
            scroll_areas: smallvec::SmallVec::new(),
            a11y: None,
            sub_a11y: smallvec::SmallVec::new(),
            focusable: false,
            focus_contract: None,
            text_input_mode: TextInputMode::None,
            focus_emits: smallvec::SmallVec::new(),
            focus_visual: None,
            overlays: smallvec::SmallVec::new(),
            icons: Vec::new(),
            surfaces: smallvec::SmallVec::new(),
            inspector_params: Vec::new(),
            outset_outlines: Vec::new(),
            concentric_prim_fallbacks: smallvec::SmallVec::new(),
            concentric_outer: None,
        }
    }
}

impl WidgetOutput {
    pub fn push_concentric_primitive(
        &mut self,
        prim: GpuPrimitiveInstance,
        fallback_base_radii: [f32; 4],
    ) -> usize {
        let idx = self.primitives.len();
        self.primitives.push(prim);
        self.concentric_prim_fallbacks
            .push((idx, fallback_base_radii));
        idx
    }

    pub fn mark_concentric_primitive(&mut self, prim_idx: usize, fallback_base_radii: [f32; 4]) {
        self.concentric_prim_fallbacks
            .push((prim_idx, fallback_base_radii));
    }

    #[must_use]
    pub const fn with_concentric_outer(
        mut self,
        outer_rect: Rect,
        outer_base_radii: [f32; 4],
    ) -> Self {
        self.concentric_outer = Some((outer_rect, outer_base_radii));
        self
    }
    #[must_use]
    pub const fn with_pass_layer(mut self, pass_layer: PassLayer) -> Self {
        self.pass_layer = pass_layer;
        self
    }

    #[must_use]
    pub fn with_surface(mut self, chrome: SurfaceChrome) -> Self {
        self.surfaces.push(chrome);
        self
    }

    #[must_use]
    pub fn push_inspector_params(&mut self, params: unbound_gpu::GpuInspectorParams) -> u32 {
        let idx = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
        self.inspector_params.push(params);
        idx
    }
    pub fn with_sub_control(
        &mut self,
        sub_key: u64,
        hit: HitRegion,
        a11y: A11yNode,
        focusable: bool,
    ) -> &mut Self {
        self.sub_hits.push(hit);
        self.sub_a11y.push((sub_key, a11y));
        if focusable {
            self.focus_emits
                .push(FocusEmit::Node(FocusNode::new(FocusId::new(sub_key))));
        }
        self
    }

    #[must_use]
    pub const fn with_text_input_mode(mut self, mode: TextInputMode) -> Self {
        self.text_input_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_focus_visual(mut self, spec: FocusVisualSpec) -> Self {
        self.focus_visual = Some(spec);
        self
    }

    pub fn record_outset_outline(&mut self, spec: OutsetOutlineSpec) -> &mut Self {
        self.outset_outlines.push(spec);
        self
    }

    #[must_use]
    pub fn with_focus_contract(mut self, contract: crate::ergonomics::FocusContract) -> Self {
        self.focus_contract = Some(contract);
        self
    }

    pub fn push_focus_node(&mut self, node: FocusNode) -> &mut Self {
        self.focus_emits.push(FocusEmit::Node(node));
        self
    }

    pub fn begin_focus_scope(&mut self, scope: FocusScope) -> &mut Self {
        self.focus_emits.push(FocusEmit::BeginScope(scope));
        self
    }

    pub fn end_focus_scope(&mut self) -> &mut Self {
        self.focus_emits.push(FocusEmit::EndScope);
        self
    }

    pub fn with_focus_scope<F>(&mut self, scope: FocusScope, build: F) -> &mut Self
    where
        F: FnOnce(&mut Self),
    {
        self.begin_focus_scope(scope);
        build(self);
        self.end_focus_scope();
        self
    }

    #[must_use]
    pub fn with_hit_ui(
        mut self,
        node: u64,
        z: u32,
        rect: Rect,
        cursor: unbound_input::CursorKind,
    ) -> Self {
        self.hit = Some(HitRegion::ui(node, z, rect).with_cursor(cursor));
        self
    }

    #[must_use]
    pub fn primitive_uses_payload(prim: &GpuPrimitiveInstance) -> bool {
        let uses_by_type = matches!(
            prim.prim_type(),
            unbound_gpu::data::PrimType::Glyph
                | unbound_gpu::data::PrimType::GlyphColor
                | unbound_gpu::data::PrimType::Image
                | unbound_gpu::data::PrimType::Curve
                | unbound_gpu::data::PrimType::ProceduralGrid
                | unbound_gpu::data::PrimType::Triangle
                | unbound_gpu::data::PrimType::Arc
        );
        let flags = (prim.prim_type_and_flags >> 16) as u16;
        let has_payload_flag = (flags
            & (unbound_gpu::data::PrimFlags::GRADIENT_ANY.bits()
                | unbound_gpu::data::PrimFlags::CHECKERBOARD.bits()))
            != 0;
        uses_by_type || has_payload_flag
    }

    pub fn extend_primitives_and_payloads(
        dst_primitives: &mut Vec<GpuPrimitiveInstance>,
        dst_payloads: &mut Vec<GpuPayload>,
        mut src_primitives: Vec<GpuPrimitiveInstance>,
        src_payloads: Vec<GpuPayload>,
    ) {
        let payload_base = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
        if payload_base != 0 {
            for prim in &mut src_primitives {
                if Self::primitive_uses_payload(prim) {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
            }
        }
        dst_primitives.extend(src_primitives);
        dst_payloads.extend(src_payloads);
    }

    pub fn push_clip(&mut self, node: GpuClipNode) -> u32 {
        let index = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        self.clips.push(node);
        index
    }

    pub fn push_transform(&mut self, transform: GpuTransform) -> u32 {
        self.transforms.push(transform);
        u32::try_from(self.transforms.len()).unwrap_or(unbound_gpu::data::TRANSFORM_INDEX_MASK)
    }

    pub fn extend(&mut self, mut other: WidgetOutput) {
        let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        let transform_base = u32::try_from(self.transforms.len()).unwrap_or(u32::MAX);
        if payload_base != 0 || clip_base != 0 || transform_base != 0 {
            for prim in &mut other.primitives {
                if payload_base != 0 && Self::primitive_uses_payload(prim) {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
                if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                    prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
                }
                if transform_base != 0 {
                    let raw_idx = prim.transform_index();
                    if raw_idx != 0 {
                        let anim_bit = prim.transform_idx & unbound_gpu::TRANSFORM_ANIMATED_BIT;
                        prim.transform_idx = anim_bit
                            | (raw_idx.saturating_add(transform_base)
                                & unbound_gpu::data::TRANSFORM_INDEX_MASK);
                    }
                }
            }
        }
        if !other.inspector_params.is_empty() {
            let inspector_base = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
            if inspector_base != 0 {
                for payload in &mut other.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
                for overlay in &mut other.overlays {
                    for payload in &mut overlay.payloads {
                        if let Some(idx) = payload.image_extended_inspector_idx() {
                            *payload = payload
                                .with_extended_inspector_idx(idx.saturating_add(inspector_base));
                        }
                    }
                }
            }
            self.inspector_params.extend(other.inspector_params);
        }
        self.primitives.extend(other.primitives);
        self.payloads.extend(other.payloads);
        self.clips.extend(other.clips);
        self.transforms.extend(other.transforms);
        let other_root_node = other.hit.as_ref().map(|hit| hit.node);
        if self.hit.is_none() {
            self.hit = other.hit;
        } else if let Some(hit) = other.hit {
            self.sub_hits.push(hit);
        }
        self.sub_hits.extend(other.sub_hits);
        if self.a11y.is_none() {
            self.a11y = other.a11y;
        } else if let Some(node) = other.a11y {
            let sub_key = other_root_node
                .or_else(|| other.sub_a11y.first().map(|(k, _)| k.wrapping_sub(1)))
                .unwrap_or_else(|| {
                    self.hit
                        .as_ref()
                        .map_or(0, |hit| hit.node)
                        .wrapping_add(self.sub_a11y.len() as u64 + 1)
                });
            self.sub_a11y.push((sub_key, node));
        }
        self.sub_a11y.extend(other.sub_a11y);
        if !self.text_input_mode.is_active() && other.text_input_mode.is_active() {
            self.text_input_mode = other.text_input_mode;
        }
        self.focusable |= other.focusable;
        if self.focus_contract.is_none() {
            self.focus_contract = other.focus_contract;
        }
        self.focus_emits.extend(other.focus_emits);
        if other.focus_visual.is_some() {
            self.focus_visual = other.focus_visual;
        }
        self.scroll_areas.extend(other.scroll_areas);
        self.overlays.extend(other.overlays);
        relocate_and_append_icons(&mut self.icons, other.icons, clip_base, transform_base);
    }

    pub fn flatten_overlays_for_preview(&mut self) {
        if self.overlays.is_empty() {
            return;
        }
        let overlays = core::mem::take(&mut self.overlays);
        let prim_max_z = self
            .primitives
            .iter()
            .map(GpuPrimitiveInstance::depth_u16)
            .max();
        let icon_max_z = self.icons.iter().map(|c| c.options.z).max();
        let base_z = prim_max_z
            .into_iter()
            .chain(icon_max_z)
            .max()
            .unwrap_or(500)
            .min(unbound_abi::LayerTier::FLOW_MAX.saturating_sub(32));
        for mut ov in overlays {
            let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
            let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            for prim in &mut ov.primitives {
                let z = base_z
                    .saturating_add(1)
                    .saturating_add(prim.depth_u16())
                    .min(unbound_abi::LayerTier::FLOW_MAX);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, prim.opacity());
                if payload_base != 0 && Self::primitive_uses_payload(prim) {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
                if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                    prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
                }
            }
            for cmd in &mut ov.icons {
                cmd.options.z = base_z
                    .saturating_add(1)
                    .saturating_add(cmd.options.z)
                    .min(unbound_abi::LayerTier::FLOW_MAX);
            }
            relocate_and_append_icons(&mut self.icons, ov.icons, clip_base, 0);
            self.primitives.extend(ov.primitives);
            self.payloads.extend(ov.payloads);
            self.clips.extend(ov.clips);
            for (sub_key, sub_node) in ov.a11y {
                if self.a11y.is_none() {
                    self.a11y = Some(sub_node);
                } else {
                    self.sub_a11y.push((sub_key, sub_node));
                }
            }
        }
    }

    pub fn append_child_primitives(&mut self, mut child: WidgetOutput) {
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        if !child.inspector_params.is_empty() {
            let inspector_base = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
            if inspector_base != 0 {
                for payload in &mut child.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
            }
            self.inspector_params.extend(child.inspector_params);
        }
        relocate_and_append_primitives(
            &mut self.primitives,
            &mut self.payloads,
            &mut self.clips,
            child.primitives,
            child.payloads,
            child.clips,
        );
        relocate_and_append_icons(&mut self.icons, child.icons, clip_base, 0);
        self.surfaces.extend(child.surfaces);
    }
}

fn relocate_and_append_primitives(
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_payloads: &mut Vec<GpuPayload>,
    dst_clips: &mut Vec<GpuClipNode>,
    mut src_primitives: Vec<GpuPrimitiveInstance>,
    src_payloads: Vec<GpuPayload>,
    src_clips: Vec<GpuClipNode>,
) {
    let payload_base = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
    let clip_base = u32::try_from(dst_clips.len()).unwrap_or(CLIP_NONE - 1);
    if payload_base != 0 || clip_base != 0 {
        for prim in &mut src_primitives {
            if payload_base != 0 && WidgetOutput::primitive_uses_payload(prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
            }
        }
    }
    dst_primitives.extend(src_primitives);
    dst_payloads.extend(src_payloads);
    dst_clips.extend(src_clips);
}

fn relocate_and_append_icons(
    dst_icons: &mut Vec<IconDrawCommand>,
    mut src_icons: Vec<IconDrawCommand>,
    clip_base: u32,
    transform_base: u32,
) {
    if clip_base != 0 || transform_base != 0 {
        for cmd in &mut src_icons {
            if clip_base != 0 && cmd.clip_idx != CLIP_NONE {
                cmd.clip_idx = cmd.clip_idx.saturating_add(clip_base);
            }
            if transform_base != 0 {
                let raw_idx = cmd.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK;
                if raw_idx != 0 {
                    let anim_bit = cmd.transform_idx & unbound_gpu::TRANSFORM_ANIMATED_BIT;
                    cmd.transform_idx = anim_bit
                        | (raw_idx.saturating_add(transform_base)
                            & unbound_gpu::data::TRANSFORM_INDEX_MASK);
                }
            }
        }
    }
    dst_icons.extend(src_icons);
}

#[must_use]
pub fn transform_clip_node(mut node: GpuClipNode, affine: &unbound_math::Affine2) -> GpuClipNode {
    let [min_x, min_y, max_x, max_y] = node.aabb_clip;
    let aabb_rect = Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    );
    let transformed_aabb = affine.transform_rect_bounds(&aabb_rect);
    node.aabb_clip = [
        transformed_aabb.min().x,
        transformed_aabb.min().y,
        transformed_aabb.max().x,
        transformed_aabb.max().y,
    ];
    if is_finite_rounded_clip(node.rounded_clip_0) {
        let r0 = center_half_rect(node.rounded_clip_0);
        node.rounded_clip_0 = affine.transform_rect_bounds(&r0).to_center_half();
    }
    if is_finite_rounded_clip(node.rounded_clip_1) {
        let r1 = center_half_rect(node.rounded_clip_1);
        node.rounded_clip_1 = affine.transform_rect_bounds(&r1).to_center_half();
    }
    node
}

#[must_use]
pub fn intersect_clip_nodes(outer: &GpuClipNode, inner: &GpuClipNode) -> GpuClipNode {
    let aabb = [
        outer.aabb_clip[0].max(inner.aabb_clip[0]),
        outer.aabb_clip[1].max(inner.aabb_clip[1]),
        outer.aabb_clip[2].min(inner.aabb_clip[2]),
        outer.aabb_clip[3].min(inner.aabb_clip[3]),
    ];
    let mut node = GpuClipNode::from_aabb(aabb);
    type RoundedClipSlot = ([f32; 4], [u16; 4], f32);
    let mut slots: [Option<RoundedClipSlot>; 2] = [None, None];
    let mut count = 0usize;
    for (rect, radii, corner_n) in [
        (outer.rounded_clip_0, outer.radii_0, outer.corner_n[0]),
        (outer.rounded_clip_1, outer.radii_1, outer.corner_n[1]),
        (inner.rounded_clip_0, inner.radii_0, inner.corner_n[0]),
        (inner.rounded_clip_1, inner.radii_1, inner.corner_n[1]),
    ] {
        if radii != [0; 4] && count < 2 {
            slots[count] = Some((rect, radii, corner_n));
            count += 1;
        }
    }
    if let Some((rect, radii, corner_n)) = slots[0] {
        node.rounded_clip_0 = rect;
        node.radii_0 = radii;
        node.corner_n[0] = corner_n;
    }
    if let Some((rect, radii, corner_n)) = slots[1] {
        node.rounded_clip_1 = rect;
        node.radii_1 = radii;
        node.corner_n[1] = corner_n;
    }
    if outer.is_corner_exempt() || inner.is_corner_exempt() {
        node.set_corner_exempt(true);
    }
    node
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct OverlaySurfaceAuditRecord {
    pub node: u64,
    pub rect: Rect,
    pub resolved_fill_opacity: f32,
    pub z: u16,
}

#[derive(Default)]
pub struct SceneCollector {
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub canvas_primitives: Vec<GpuPrimitiveInstance>,
    pub canvas_primitive_count: u32,
    canvas_node_spans: FxHashMap<u64, (u32, u32)>,
    pub transforms: Vec<GpuTransform>,
    pub clips: Vec<GpuClipNode>,
    pub payloads: Vec<GpuPayload>,
    pub inspector_params: Vec<unbound_gpu::GpuInspectorParams>,
    pub regions: Vec<HitRegion>,
    pub hit_owners: Vec<(u64, u64)>,
    pub overlay_hit_owners: Vec<(u64, u64)>,
    pub semantics: Semantics,
    semantic_nodes: FxHashSet<u64>,
    prev_semantic_nodes: FxHashSet<u64>,
    semantic_key_added_this_frame: bool,
    semantic_hierarchy_initialized: bool,
    sem_links_scratch: Vec<(u64, u64)>,
    sem_index_scratch: FxHashMap<u64, usize>,
    sem_groups_scratch: Vec<(u64, Vec<u64>)>,
    sem_moved_scratch: FxHashSet<u64>,
    sem_seen_extra_scratch: FxHashSet<u64>,
    sem_existing_scratch: Vec<u64>,
    pub focus_tree: FocusTree,
    pub scroll_areas: Vec<ScrollableArea>,
    pub node_spans: FxHashMap<u64, (u32, u32)>,
    pub backdrops: Vec<crate::overlay::BackdropRequest>,
    backdrop_surface_bindings: Vec<BackdropSurfaceBinding>,
    surface_context: SurfaceContext,
    corner_context: CornerContext,
    outline_metrics: OutlineMetrics,
    focus_visual_policy: FocusVisualPolicy,
    clip_stack: Vec<ClipStackEntry>,
    container_stack: Vec<ContainerCornerScope>,
    top_scroll_clip: Option<(u32, Rect)>,
    focus_adorner_spans: FxHashMap<u64, (u32, u32)>,
    focus_adorner_contexts: FxHashMap<u64, FocusAdornerContext>,
    self_focusable_scope_adorners: FxHashMap<u64, (Rect, FocusAdornerContext)>,
    focusable_node_adorners: FxHashMap<u64, (Rect, FocusAdornerContext)>,
    transform_stack: Vec<TransformStackEntry>,
    opacity_stack: Vec<f32>,
    viewport: Option<Rect>,
    overlay_z_floor: u16,
    overlay_z_alloc: FxHashMap<u64, u16>,
    next_window_overlay_slot: u16,
    pub overlay_surface_audits: Vec<OverlaySurfaceAuditRecord>,
    next_popup_slot: u16,
    next_modal_slot: u16,
    next_topmost_slot: u16,
    toast_tier_rects: Vec<(u16, Vec<Rect>)>,
    active_z_guard: Option<(u16, unbound_abi::LayerTier)>,
    layer_tier_overflows: Vec<LayerTierOverflowRecord>,
    opaque_surface_depth: u32,
    redaction_stack: Vec<RedactionMode>,
}

#[inline]
fn apply_opaque_surface_flag_to(prim: &mut GpuPrimitiveInstance, opaque_surface: bool) {
    if !opaque_surface {
        return;
    }
    prim.prim_type_and_flags |=
        u32::from(unbound_gpu::data::PrimFlags::OPAQUE_SURFACE.bits()) << 16;
}

struct OpaqueSurfaceScopeGuard<'c> {
    collector: &'c mut SceneCollector,
    prev_depth: u32,
}

impl Drop for OpaqueSurfaceScopeGuard<'_> {
    fn drop(&mut self) {
        self.collector.opaque_surface_depth = self.prev_depth;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RedactionMode {
    Placeholder {
        animated: bool,
        shimmer_phase: Option<f32>,
        wave_origin_x: Option<f32>,
        wave_span_px: Option<f32>,
        reduced_motion: bool,
    },
}

impl Default for RedactionMode {
    fn default() -> Self {
        Self::static_placeholder()
    }
}

impl RedactionMode {
    #[must_use]
    pub const fn static_placeholder() -> Self {
        Self::Placeholder {
            animated: false,
            shimmer_phase: None,
            wave_origin_x: None,
            wave_span_px: None,
            reduced_motion: true,
        }
    }

    #[must_use]
    pub const fn animated_placeholder(shimmer_phase: f32) -> Self {
        Self::Placeholder {
            animated: true,
            shimmer_phase: Some(shimmer_phase),
            wave_origin_x: None,
            wave_span_px: None,
            reduced_motion: false,
        }
    }

    #[must_use]
    pub fn from_motion_policy(
        policy: unbound_anim::MotionPolicy,
        shimmer_phase: Option<f32>,
    ) -> Self {
        let reduced = policy.should_snap_for(unbound_anim::MotionCategory::Decorative, false);
        Self::Placeholder {
            animated: !reduced && shimmer_phase.is_some(),
            shimmer_phase,
            wave_origin_x: None,
            wave_span_px: None,
            reduced_motion: reduced,
        }
    }

    #[must_use]
    pub const fn with_wave(mut self, origin_x: Option<f32>, span_px: Option<f32>) -> Self {
        match &mut self {
            Self::Placeholder {
                wave_origin_x,
                wave_span_px,
                ..
            } => {
                *wave_origin_x = origin_x;
                *wave_span_px = span_px;
            }
        }
        self
    }

    #[inline]
    #[must_use]
    pub const fn should_animate_shimmer(self) -> bool {
        match self {
            Self::Placeholder {
                animated,
                reduced_motion,
                ..
            } => animated && !reduced_motion,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RedactionConfig {
    pub glyph_y_overlap_ratio: f32,
    pub glyph_max_gap_px: f32,
    pub text_radius_px: f32,
    pub media_radius_px: f32,
}

impl Default for RedactionConfig {
    fn default() -> Self {
        Self {
            glyph_y_overlap_ratio: 0.35,
            glyph_max_gap_px: 12.0,
            text_radius_px: 4.0,
            media_radius_px: 6.0,
        }
    }
}

struct RedactionScopeGuard<'c> {
    collector: &'c mut SceneCollector,
    prev_len: usize,
}

impl Drop for RedactionScopeGuard<'_> {
    fn drop(&mut self) {
        self.collector.redaction_stack.truncate(self.prev_len);
    }
}

#[derive(Clone, Copy)]
struct CoalescedGlyphSpan {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    max_z: u16,
    opacity: f32,
    clip_idx: u32,
    transform_idx: u32,
}

#[expect(clippy::too_many_arguments)]
fn build_redacted_skeleton_prim(
    rect: Rect,
    radius_px: f32,
    z: u16,
    opacity: f32,
    clip_idx: u32,
    transform_idx: u32,
    mode: RedactionMode,
    payloads: &mut Vec<GpuPayload>,
) -> GpuPrimitiveInstance {
    let mut prim = primitive::surface(rect, radius_px, Token::SKELETON_BASE, z);
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    prim.clip_idx = clip_idx;
    prim.transform_idx = transform_idx;

    if let RedactionMode::Placeholder {
        animated: true,
        shimmer_phase,
        wave_origin_x,
        wave_span_px,
        reduced_motion: false,
    } = mode
    {
        let phase = shimmer_phase.unwrap_or(0.0);
        let t = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
        let band_px = crate::skeleton::SKELETON_SHIMMER_BAND_PX;
        let span_px = wave_span_px
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(crate::skeleton::SKELETON_DEFAULT_WAVE_SPAN_PX)
            .max(band_px);
        let origin_x = if let Some(explicit_origin) = wave_origin_x.filter(|v| v.is_finite()) {
            explicit_origin
        } else if wave_span_px.is_none() && rect.origin.x.is_finite() && rect.origin.x >= span_px {
            (rect.origin.x / span_px).floor() * span_px
        } else {
            0.0
        };
        let u = (t / crate::skeleton::SKELETON_ACTIVE_DUTY).min(1.0);
        let wave_start_px = origin_x - band_px + u * (span_px + band_px);
        let wave_end_px = wave_start_px + band_px;
        let rect_w = rect.width().max(1e-3);
        let start_x = (wave_start_px - rect.origin.x) / rect_w;
        let end_x = (wave_end_px - rect.origin.x) / rect_w;

        let payload_idx = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
        payloads.push(GpuPayload::gradient_linear_mirrored(
            [start_x, 0.0],
            [end_x, 0.0],
            u32::from(Token::SKELETON_BASE.raw()),
            u32::from(Token::SKELETON_SHIMMER.raw()),
            crate::skeleton::SKELETON_SHIMMER_EXPONENT,
        ));
        prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            unbound_gpu::data::BlendMode::Normal,
            unbound_gpu::data::PrimFlags::with_sub(
                unbound_gpu::data::SubElement::Background,
                unbound_gpu::data::PrimFlags::GRADIENT_LINEAR,
            )
            .bits(),
        );
        prim.extra_payload_idx = payload_idx;
    }

    prim
}

fn redact_widget_output(output: &mut WidgetOutput, mode: RedactionMode, config: RedactionConfig) {
    output.hit = None;
    output.sub_hits.clear();
    output.a11y = None;
    output.sub_a11y.clear();
    output.focusable = false;
    output.focus_emits.clear();
    output.focus_visual = None;
    output.scroll_areas.clear();
    output.overlays.clear();
    output.surfaces.clear();
    output.outset_outlines.clear();
    output.inspector_params.clear();
    output.payloads.clear();
    output.concentric_prim_fallbacks.clear();

    let mut projected = Vec::with_capacity(output.primitives.len().min(64) + output.icons.len());
    let mut glyph_items: Vec<CoalescedGlyphSpan> = Vec::new();
    let mut image_items: Vec<(Rect, u16, f32, u32, u32)> = Vec::new();
    let mut redacted_control_rects: Vec<(Rect, u32, u32)> = Vec::new();
    let mut new_payloads: Vec<GpuPayload> = Vec::new();

    let is_layout_panel_surface = |fill_token_raw: u32| -> bool {
        fill_token_raw == u32::from(Token::CANVAS_BACKDROP.raw())
            || fill_token_raw == u32::from(Token::HEADER_BG.raw())
            || fill_token_raw == u32::from(Token::NAV_BG.raw())
            || fill_token_raw == u32::from(Token::NAV_CONTENT_BG.raw())
            || fill_token_raw == u32::from(Token::WORKSPACE_SURFACE.raw())
            || fill_token_raw == u32::from(Token::STATUS_BAR_SURFACE.raw())
            || fill_token_raw == u32::from(Token::WORKSPACE_NESTED_BG_1.raw())
            || fill_token_raw == u32::from(Token::WORKSPACE_NESTED_BG_2.raw())
            || fill_token_raw == u32::from(Token::WORKSPACE_NESTED_BG_3.raw())
            || fill_token_raw == u32::from(Token::EXPANDER_CONTENT_BG.raw())
            || fill_token_raw == u32::from(Token::CHROME_SURFACE.raw())
            || fill_token_raw == u32::from(Token::CODE_BG.raw())
            || fill_token_raw == u32::from(Token::OVERLAY_BG.raw())
            || fill_token_raw == u32::from(Token::HUD_BG.raw())
    };

    let is_neutral_container_surface = |fill_token_raw: u32| -> bool {
        fill_token_raw == u32::from(Token::NONE.raw())
            || fill_token_raw == u32::from(Token::SURFACE.raw())
            || fill_token_raw == u32::from(Token::SURFACE_RAISED.raw())
            || fill_token_raw == u32::from(Token::SURFACE_SUNKEN.raw())
            || fill_token_raw == u32::from(Token::CARD_BG.raw())
            || is_layout_panel_surface(fill_token_raw)
    };

    for mut prim in output.primitives.drain(..) {
        match prim.prim_type() {
            PrimType::Glyph | PrimType::GlyphColor => {
                let w = prim.size[0];
                let h = prim.size[1];
                let opacity = prim.opacity();
                if w > 0.0 && h > 0.0 && opacity > 0.0 && w.is_finite() && h.is_finite() {
                    glyph_items.push(CoalescedGlyphSpan {
                        min_x: prim.local_pos[0],
                        min_y: prim.local_pos[1],
                        max_x: prim.local_pos[0] + w,
                        max_y: prim.local_pos[1] + h,
                        max_z: prim.depth_u16(),
                        opacity,
                        clip_idx: prim.clip_idx,
                        transform_idx: prim.transform_idx,
                    });
                }
            }
            PrimType::Image => {
                let w = prim.size[0];
                let h = prim.size[1];
                let opacity = prim.opacity();
                if w > 0.0 && h > 0.0 && opacity > 0.0 && w.is_finite() && h.is_finite() {
                    image_items.push((
                        Rect::new(prim.local_pos[0], prim.local_pos[1], w, h),
                        prim.depth_u16(),
                        opacity,
                        prim.clip_idx,
                        prim.transform_idx,
                    ));
                }
            }
            PrimType::RoundedRect => {
                let w = prim.size[0];
                let h = prim.size[1];
                let opacity = prim.opacity();
                let border_w = f16_to_f32(prim.border_width);
                let fill_raw = prim.fill_token_or_uv;
                let neutral_bg = is_neutral_container_surface(fill_raw);
                let layout_panel = is_layout_panel_surface(fill_raw);
                let is_small_bordered_control = !layout_panel
                    && neutral_bg
                    && border_w > 0.0
                    && ((w <= 40.0 && h <= 40.0)
                        || ((fill_raw == u32::from(Token::NONE.raw())
                            || fill_raw == u32::from(Token::SURFACE.raw()))
                            && w <= 240.0
                            && h <= 36.0));
                let is_small_sunken_control =
                    fill_raw == u32::from(Token::SURFACE_SUNKEN.raw()) && h <= 36.0 && w <= 320.0;
                if (!neutral_bg || is_small_bordered_control || is_small_sunken_control)
                    && w > 0.0
                    && h > 0.0
                    && opacity > 0.0
                    && w.is_finite()
                    && h.is_finite()
                {
                    let rect = Rect::new(prim.local_pos[0], prim.local_pos[1], w, h);
                    let mut skel = build_redacted_skeleton_prim(
                        rect,
                        config.text_radius_px,
                        prim.depth_u16(),
                        opacity,
                        prim.clip_idx,
                        prim.transform_idx,
                        mode,
                        &mut new_payloads,
                    );
                    skel.corner_radii = prim.corner_radii;
                    projected.push(skel);
                    redacted_control_rects.push((rect, prim.clip_idx, prim.transform_idx));
                } else {
                    let (_, blend, flags) =
                        GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
                    let strip_mask = unbound_gpu::data::PrimFlags::GRADIENT_LINEAR.bits()
                        | unbound_gpu::data::PrimFlags::GRADIENT_RADIAL.bits()
                        | unbound_gpu::data::PrimFlags::CHECKERBOARD.bits();
                    let cleaned_flags = flags & !strip_mask;
                    if cleaned_flags != flags {
                        prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                            PrimType::RoundedRect,
                            blend,
                            cleaned_flags,
                        );
                    }
                    prim.extra_payload_idx = 0;
                    projected.push(prim);
                }
            }
            PrimType::Stroke
            | PrimType::Shadow
            | PrimType::Line
            | PrimType::Curve
            | PrimType::ProceduralGrid
            | PrimType::Triangle
            | PrimType::Arc
            | PrimType::ConcaveCorner => {}
        }
    }

    let is_inside_redacted_control =
        |cx: f32, cy: f32, clip_idx: u32, transform_idx: u32| -> bool {
            redacted_control_rects.iter().any(|(rect, c_idx, t_idx)| {
                *c_idx == clip_idx
                    && *t_idx == transform_idx
                    && cx >= rect.origin.x
                    && cx <= rect.origin.x + rect.width()
                    && cy >= rect.origin.y
                    && cy <= rect.origin.y + rect.height()
            })
        };

    for (rect, depth, opacity, clip_idx, transform_idx) in image_items {
        let cx = rect.origin.x + rect.width() * 0.5;
        let cy = rect.origin.y + rect.height() * 0.5;
        if is_inside_redacted_control(cx, cy, clip_idx, transform_idx) {
            continue;
        }
        projected.push(build_redacted_skeleton_prim(
            rect,
            config.media_radius_px,
            depth,
            opacity,
            clip_idx,
            transform_idx,
            mode,
            &mut new_payloads,
        ));
    }

    if !redacted_control_rects.is_empty() {
        glyph_items.retain(|g| {
            let cx = (g.min_x + g.max_x) * 0.5;
            let cy = (g.min_y + g.max_y) * 0.5;
            !is_inside_redacted_control(cx, cy, g.clip_idx, g.transform_idx)
        });
    }

    glyph_items.sort_by(|a, b| {
        a.clip_idx
            .cmp(&b.clip_idx)
            .then_with(|| a.transform_idx.cmp(&b.transform_idx))
            .then_with(|| ((a.min_y + a.max_y) * 0.5).total_cmp(&((b.min_y + b.max_y) * 0.5)))
            .then_with(|| a.min_x.total_cmp(&b.min_x))
    });

    struct GlyphLine {
        clip_idx: u32,
        transform_idx: u32,
        min_y: f32,
        max_y: f32,
        items: Vec<CoalescedGlyphSpan>,
    }

    let mut lines: Vec<GlyphLine> = Vec::new();
    for g in glyph_items {
        let mut placed = false;
        for line in lines.iter_mut().rev() {
            if line.clip_idx != g.clip_idx || line.transform_idx != g.transform_idx {
                break;
            }
            let overlap_y = g.max_y.min(line.max_y) - g.min_y.max(line.min_y);
            let min_h = (g.max_y - g.min_y).min(line.max_y - line.min_y).max(1e-3);
            if overlap_y >= min_h * config.glyph_y_overlap_ratio {
                line.min_y = line.min_y.min(g.min_y);
                line.max_y = line.max_y.max(g.max_y);
                line.items.push(g);
                placed = true;
                break;
            }
        }
        if !placed {
            lines.push(GlyphLine {
                clip_idx: g.clip_idx,
                transform_idx: g.transform_idx,
                min_y: g.min_y,
                max_y: g.max_y,
                items: vec![g],
            });
        }
    }

    let mut coalesced: Vec<CoalescedGlyphSpan> = Vec::new();
    for mut line in lines {
        line.items.sort_by(|a, b| a.min_x.total_cmp(&b.min_x));
        let mut line_spans: Vec<CoalescedGlyphSpan> = Vec::new();
        for g in line.items {
            if let Some(last) = line_spans.last_mut()
                && g.min_x - last.max_x <= config.glyph_max_gap_px
            {
                last.max_x = last.max_x.max(g.max_x);
                last.min_y = last.min_y.min(g.min_y);
                last.max_y = last.max_y.max(g.max_y);
                last.max_z = last.max_z.max(g.max_z);
                last.opacity = last.opacity.max(g.opacity);
                continue;
            }
            line_spans.push(CoalescedGlyphSpan {
                min_x: g.min_x,
                min_y: g.min_y,
                max_x: g.max_x,
                max_y: g.max_y,
                max_z: g.max_z,
                opacity: g.opacity,
                clip_idx: line.clip_idx,
                transform_idx: line.transform_idx,
            });
        }
        coalesced.extend(line_spans);
    }

    for span in coalesced {
        let rect = Rect::new(
            span.min_x,
            span.min_y,
            (span.max_x - span.min_x).max(1.0),
            (span.max_y - span.min_y).max(1.0),
        );
        projected.push(build_redacted_skeleton_prim(
            rect,
            config.text_radius_px,
            span.max_z,
            span.opacity,
            span.clip_idx,
            span.transform_idx,
            mode,
            &mut new_payloads,
        ));
    }

    for cmd in output.icons.drain(..) {
        let opacity = if cmd.options.opacity.is_finite() {
            cmd.options.opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if opacity <= 0.0 {
            continue;
        }
        let side = cmd
            .options
            .size
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| cmd.rect.width().min(cmd.rect.height()));
        if side <= 0.0 || !side.is_finite() {
            continue;
        }
        let icon_rect = Rect::new(
            cmd.rect.origin.x + (cmd.rect.width() - side) * 0.5,
            cmd.rect.origin.y + (cmd.rect.height() - side) * 0.5,
            side,
            side,
        );
        let cx = icon_rect.origin.x + icon_rect.width() * 0.5;
        let cy = icon_rect.origin.y + icon_rect.height() * 0.5;
        if is_inside_redacted_control(cx, cy, cmd.clip_idx, cmd.transform_idx) {
            continue;
        }
        projected.push(build_redacted_skeleton_prim(
            icon_rect,
            config.media_radius_px,
            cmd.options.z,
            opacity,
            cmd.clip_idx,
            cmd.transform_idx,
            mode,
            &mut new_payloads,
        ));
    }

    output.primitives = projected;
    output.payloads = new_payloads;
}

#[derive(Copy, Clone, Debug)]
struct BackdropSurfaceBinding {
    base_primitive_idx: usize,
    highlight_primitive_idx: Option<usize>,
    audit_idx: Option<usize>,
    is_canvas: bool,
    role: SurfaceRole,
    has_fill_override: bool,
    chrome_opacity: f32,
    effective_opacity: f32,
    backdrop_idx: usize,
}

#[derive(Copy, Clone, Debug)]
struct ClipStackEntry {
    index: u32,
    bounds: Rect,
    hit_bounds: Option<Rect>,
    kind: ClipKind,
}

#[derive(Copy, Clone, Debug)]
struct TransformStackEntry {
    index: u32,
    visual_affine: unbound_math::Affine2,
    hit_affine: Option<unbound_math::Affine2>,
}

#[derive(Copy, Clone, Debug)]
struct FocusAdornerContext {
    scroll_clip: Option<(u32, Rect)>,
    active_clip_idx: Option<u32>,
    active_transform_idx: Option<u32>,
    active_transform: Option<unbound_math::Affine2>,
    z_inner: u16,
    z_outer: u16,
    opacity: f32,
}

#[must_use]
pub fn build_focus_adorner_primitives(
    spec: FocusVisualSpec,
    z_inner: u16,
    z_outer: u16,
    clip_idx: u32,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    build_focus_adorner_primitives_with_metrics(
        spec,
        OutlineMetrics::default(),
        CornerContext::default(),
        z_inner,
        z_outer,
        clip_idx,
        opacity,
    )
}

#[must_use]
pub fn build_focus_adorner_primitives_with_metrics(
    spec: FocusVisualSpec,
    metrics: OutlineMetrics,
    corner: CornerContext,
    z_inner: u16,
    z_outer: u16,
    clip_idx: u32,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    let (margin_x, margin_y) = spec.margin.outset_with_metrics(metrics);
    let outer_rect = Rect::new(
        spec.rect.origin.x - margin_x,
        spec.rect.origin.y - margin_y,
        spec.rect.size.x + margin_x * 2.0,
        spec.rect.size.y + margin_y * 2.0,
    );
    build_focus_adorner_primitives_for_outer_rect(
        spec, outer_rect, metrics, corner, z_inner, z_outer, clip_idx, opacity,
    )
}

#[must_use]
pub fn build_focus_adorner_primitives_from_theme(
    spec: FocusVisualSpec,
    theme: &ThemeState,
    corner: CornerContext,
    z_inner: u16,
    z_outer: u16,
    clip_idx: u32,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    build_focus_adorner_primitives_with_metrics(
        spec,
        theme.outline_metrics(),
        corner,
        z_inner,
        z_outer,
        clip_idx,
        opacity,
    )
}

#[expect(clippy::too_many_arguments)]
fn build_focus_adorner_primitives_for_outer_rect(
    spec: FocusVisualSpec,
    outer_rect: Rect,
    metrics: OutlineMetrics,
    corner: CornerContext,
    z_inner: u16,
    z_outer: u16,
    clip_idx: u32,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    let outer_stroke_width = if metrics.focus_ring_outer_width.is_finite() {
        metrics.focus_ring_outer_width.max(0.0)
    } else {
        FOCUS_ADORNER_OUTER_STROKE_WIDTH
    };
    let inner_stroke_width = if metrics.focus_ring_inner_width.is_finite() {
        metrics.focus_ring_inner_width.max(0.0)
    } else {
        FOCUS_ADORNER_INNER_STROKE_WIDTH
    };
    let inner_rect = Rect::new(
        outer_rect.origin.x + outer_stroke_width,
        outer_rect.origin.y + outer_stroke_width,
        (outer_rect.size.x - outer_stroke_width * 2.0).max(0.0),
        (outer_rect.size.y - outer_stroke_width * 2.0).max(0.0),
    );
    let (r_inner, r_outer) = spec.concentric_radii_with(metrics, corner);
    let effective_n = corner.settings.effective_n();
    let base_opacity = opacity.clamp(0.0, 1.0);

    let mut inner = primitive::instance(
        inner_rect,
        [r_inner; 4],
        Token::NONE,
        Token::FOCUS_RING_INNER,
        inner_stroke_width,
        0.0,
        unbound_gpu::data::PrimType::Stroke,
        unbound_gpu::data::SubElement::FocusRing,
        z_inner,
    );
    inner.set_corner_n(effective_n);
    inner.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z_inner,
        if spec.double_layer { base_opacity } else { 0.0 },
    );
    inner.clip_idx = clip_idx;
    inner.transform_idx = 0;

    let mut outer = primitive::instance(
        outer_rect,
        [r_outer; 4],
        Token::NONE,
        Token::FOCUS_RING,
        outer_stroke_width,
        0.0,
        unbound_gpu::data::PrimType::Stroke,
        unbound_gpu::data::SubElement::FocusRing,
        z_outer,
    );
    outer.set_corner_n(effective_n);
    outer.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_outer, base_opacity);
    outer.clip_idx = clip_idx;
    outer.transform_idx = 0;

    [inner, outer]
}

fn build_focus_adorner_primitives_in_context(
    spec: FocusVisualSpec,
    ctx: FocusAdornerContext,
    metrics: OutlineMetrics,
    corner: CornerContext,
    viewport: Option<Rect>,
) -> [GpuPrimitiveInstance; 2] {
    let world_rect = match ctx.active_transform {
        Some(affine) => affine.transform_rect_bounds(&spec.rect),
        None => spec.rect,
    };
    let (margin_x, margin_y) = spec.margin.outset_with_metrics(metrics);
    let mut outer_rect = Rect::new(
        world_rect.origin.x - margin_x,
        world_rect.origin.y - margin_y,
        world_rect.size.x + margin_x * 2.0,
        world_rect.size.y + margin_y * 2.0,
    );

    const EPS: f32 = 1e-3;
    let clip_idx = if let Some((scroll_clip_idx, scroll_rect)) = ctx.scroll_clip {
        let body_fully_inside = world_rect.min().x >= scroll_rect.min().x - EPS
            && world_rect.min().y >= scroll_rect.min().y - EPS
            && world_rect.max().x <= scroll_rect.max().x + EPS
            && world_rect.max().y <= scroll_rect.max().y + EPS;
        if body_fully_inside {
            let min_x = outer_rect.min().x.max(scroll_rect.min().x);
            let min_y = outer_rect.min().y.max(scroll_rect.min().y);
            let max_x = outer_rect.max().x.min(scroll_rect.max().x);
            let max_y = outer_rect.max().y.min(scroll_rect.max().y);
            outer_rect = Rect::new(
                min_x,
                min_y,
                (max_x - min_x).max(0.0),
                (max_y - min_y).max(0.0),
            );
        }
        scroll_clip_idx
    } else {
        if let Some(vp) = viewport
            && vp.size.x > 0.0
            && vp.size.y > 0.0
        {
            let body_overlaps_vp = world_rect.max().x > vp.min().x + EPS
                && world_rect.max().y > vp.min().y + EPS
                && world_rect.min().x < vp.max().x - EPS
                && world_rect.min().y < vp.max().y - EPS;
            if body_overlaps_vp {
                let min_x = outer_rect.min().x.max(vp.min().x);
                let min_y = outer_rect.min().y.max(vp.min().y);
                let max_x = outer_rect.max().x.min(vp.max().x);
                let max_y = outer_rect.max().y.min(vp.max().y);
                if max_x > min_x && max_y > min_y {
                    outer_rect = Rect::new(min_x, min_y, max_x - min_x, max_y - min_y);
                }
            }
        }
        CLIP_NONE
    };

    build_focus_adorner_primitives_for_outer_rect(
        spec,
        outer_rect,
        metrics,
        corner,
        ctx.z_inner,
        ctx.z_outer,
        clip_idx,
        ctx.opacity,
    )
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LayerTierOverflowRecord {
    pub key: u64,
    pub band: unbound_abi::LayerTier,
    pub z_base: u16,
    pub attempted_z: u16,
    pub clamped_z: u16,
}

#[inline]
fn is_identity_corner_context(corner: CornerContext) -> bool {
    !corner.settings.is_sharp()
        && (corner.settings.effective_radius_scale() - 1.0).abs() <= f32::EPSILON
        && (corner.settings.effective_n() - 2.0).abs() <= f32::EPSILON
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContainerCornerScope {
    pub rect: Rect,
    pub scaled_radii: [f32; 4],
    pub corner_n: f32,
}

impl ContainerCornerScope {
    #[must_use]
    pub fn from_base(rect: Rect, base_radii: [f32; 4], corner: CornerContext) -> Self {
        let scaled_radii = if corner.settings.is_sharp() {
            [0.0; 4]
        } else {
            corner.apply_to_radii(base_radii, false)
        };
        Self {
            rect,
            scaled_radii,
            corner_n: corner.settings.effective_n(),
        }
    }

    #[must_use]
    pub fn resolve_inner(
        self,
        child_rect: Rect,
        fallback_base_radii: [f32; 4],
        corner: CornerContext,
    ) -> unbound_theme::ResolvedCorner {
        corner.resolve_concentric_inner_from_scaled(
            [
                self.rect.origin.x,
                self.rect.origin.y,
                self.rect.size.x,
                self.rect.size.y,
            ],
            self.scaled_radii,
            [
                child_rect.origin.x,
                child_rect.origin.y,
                child_rect.size.x,
                child_rect.size.y,
            ],
            fallback_base_radii,
        )
    }
}

pub struct ContainerCornerGuard<'a> {
    collector: &'a mut SceneCollector,
}

impl Drop for ContainerCornerGuard<'_> {
    fn drop(&mut self) {
        let _ = self.collector.pop_container_corner();
    }
}

impl core::ops::Deref for ContainerCornerGuard<'_> {
    type Target = SceneCollector;

    fn deref(&self) -> &Self::Target {
        self.collector
    }
}

impl core::ops::DerefMut for ContainerCornerGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.collector
    }
}

fn apply_corner_to_primitive(prim: &mut GpuPrimitiveInstance, corner: CornerContext) {
    apply_corner_to_primitive_in_scope(prim, corner, None);
}

fn apply_corner_to_primitive_in_scope(
    prim: &mut GpuPrimitiveInstance,
    corner: CornerContext,
    concentric: Option<(ContainerCornerScope, [f32; 4])>,
) {
    if prim.is_corner_exempt() {
        return;
    }
    let effective_n = corner.settings.effective_n();
    match prim.prim_type() {
        PrimType::ConcaveCorner => {
            if corner.settings.is_sharp() {
                prim.corner_radii = [0; 4];
            } else {
                prim.set_corner_n(effective_n);
            }
        }
        PrimType::RoundedRect | PrimType::Image | PrimType::Stroke | PrimType::Shadow => {
            if let Some((scope, fallback_base_radii)) = concentric {
                let child_rect = Rect::new(
                    prim.local_pos[0],
                    prim.local_pos[1],
                    prim.size[0],
                    prim.size[1],
                );
                let resolved = scope.resolve_inner(child_rect, fallback_base_radii, corner);
                prim.corner_radii = f16::pack_radii(resolved.radii);
                prim.set_corner_n(resolved.corner_n);
            } else {
                let radii = f16::unpack_radii(prim.corner_radii);
                let scaled = corner.apply_to_radii(radii, false);
                prim.corner_radii = f16::pack_radii(scaled);
                prim.set_corner_n(effective_n);
            }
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

fn apply_corner_to_clip(clip: &mut GpuClipNode, corner: CornerContext) {
    if clip.is_corner_exempt() {
        return;
    }
    let effective_n = corner.settings.effective_n();
    if clip.radii_0 != [0; 4] {
        let r0 = f16::unpack_radii(clip.radii_0);
        clip.radii_0 = f16::pack_radii(corner.apply_to_radii(r0, false));
    }
    if clip.radii_0 == [0; 4] {
        clip.rounded_clip_0 = NOOP_ROUNDED_CLIP;
    }
    if clip.radii_1 != [0; 4] {
        let r1 = f16::unpack_radii(clip.radii_1);
        clip.radii_1 = f16::pack_radii(corner.apply_to_radii(r1, false));
    }
    if clip.radii_1 == [0; 4] {
        clip.rounded_clip_1 = NOOP_ROUNDED_CLIP;
    }
    clip.set_corner_n_pair(effective_n, effective_n);
}

fn apply_corner_to_backdrop(backdrop: &mut crate::overlay::BackdropRequest, corner: CornerContext) {
    backdrop.corner_radii = corner.apply_to_radii(backdrop.corner_radii, false);
    backdrop.corner_n = corner.settings.effective_n();
}

fn apply_corner_to_hit(hit: &mut HitRegion, corner: CornerContext) {
    let effective_n = corner.settings.effective_n();
    if let unbound_input::Shape::Rounded { radii, corner_n } = &mut hit.shape {
        *radii = corner.apply_to_radii(*radii, false);
        *corner_n = effective_n;
    }
    if let Some(clip) = hit.clip.as_mut() {
        if clip.radii != [0.0; 4] {
            clip.radii = corner.apply_to_radii(clip.radii, false);
        }
        clip.corner_n = effective_n;
    }
}

fn center_half_rect(slot: [f32; 4]) -> Rect {
    Rect::new(
        slot[0] - slot[2],
        slot[1] - slot[3],
        slot[2] * 2.0,
        slot[3] * 2.0,
    )
}

impl SceneCollector {
    #[must_use]
    pub fn new(root: u64) -> Self {
        Self {
            semantics: Semantics::new(root),
            surface_context: SurfaceContext::default().with_supports_backdrop(true),
            ..Self::default()
        }
    }

    pub const fn set_surface_context(&mut self, ctx: SurfaceContext) {
        self.surface_context = ctx;
        self.corner_context = ctx.corner;
    }

    #[must_use]
    pub const fn surface_context(&self) -> SurfaceContext {
        self.surface_context
    }

    pub const fn set_corner_context(&mut self, ctx: CornerContext) {
        self.corner_context = ctx;
        self.surface_context.corner = ctx;
    }

    #[must_use]
    pub const fn corner_context(&self) -> CornerContext {
        self.corner_context
    }

    pub const fn set_outline_metrics(&mut self, metrics: OutlineMetrics) {
        self.outline_metrics = metrics;
    }

    pub fn set_outline_settings(&mut self, settings: OutlineSettings) {
        self.outline_metrics = settings.metrics();
    }

    pub fn set_outline_from_theme(&mut self, theme: &ThemeState) {
        self.outline_metrics = theme.outline_metrics();
    }

    #[must_use]
    pub const fn outline_metrics(&self) -> OutlineMetrics {
        self.outline_metrics
    }

    pub const fn set_focus_visual_policy(&mut self, policy: FocusVisualPolicy) {
        self.focus_visual_policy = policy;
    }

    #[must_use]
    pub const fn focus_visual_policy(&self) -> FocusVisualPolicy {
        self.focus_visual_policy
    }

    fn apply_outset_outlines(&self, output: &mut WidgetOutput, corner_ctx: CornerContext) {
        if output.outset_outlines.is_empty() {
            return;
        }
        let outline_metrics = self.outline_metrics;
        for spec in &output.outset_outlines {
            let resolved_inner_radii = spec
                .inner_prim_index
                .and_then(|idx| output.primitives.get(idx))
                .map(|inner| f16::unpack_radii(inner.corner_radii));
            if let Some(primitive) = output.primitives.get_mut(spec.prim_index) {
                if let Some(inner_radii) = resolved_inner_radii {
                    primitive::apply_outset_outline_spec_resolved(
                        primitive,
                        *spec,
                        inner_radii,
                        outline_metrics,
                        corner_ctx,
                    );
                } else {
                    primitive::apply_outset_outline_spec(
                        primitive,
                        *spec,
                        outline_metrics,
                        corner_ctx,
                    );
                }
            }
        }
    }

    pub const fn set_active_z_guard(&mut self, guard: Option<(u16, unbound_abi::LayerTier)>) {
        self.active_z_guard = guard;
    }

    pub const fn set_active_z_base(&mut self, z_base: Option<u16>) {
        self.active_z_guard = match z_base {
            Some(z) => Some((z, unbound_abi::LayerTier::classify(z))),
            None => None,
        };
    }

    pub fn push_backdrop(&mut self, mut request: BackdropRequest) {
        apply_corner_to_backdrop(&mut request, self.corner_context);
        self.push_resolved_backdrop(request);
    }

    fn push_resolved_backdrop(&mut self, mut request: BackdropRequest) {
        if let Some(entry) = self.transform_stack.last().copied() {
            request.rect = entry.visual_affine.transform_rect_bounds(&request.rect);
        }
        if let Some(entry) = self.clip_stack.last().copied() {
            request.rect = request.rect.intersect(&entry.bounds);
        }
        if request.rect.is_empty() {
            return;
        }
        let active_opacity = self.current_opacity();
        if active_opacity < 0.9999 {
            request.opacity = (request.opacity * active_opacity).clamp(0.0, 1.0);
        }
        if let Some((z_base, band)) = self.active_z_guard {
            request.z = self.clamp_z_for_guard(request.node, z_base, band, request.z);
        }
        self.backdrops.push(request);
    }

    #[must_use]
    pub fn layer_tier_overflows(&self) -> &[LayerTierOverflowRecord] {
        &self.layer_tier_overflows
    }

    fn clamp_z_for_guard(
        &mut self,
        key: u64,
        z_base: u16,
        band: unbound_abi::LayerTier,
        z: u16,
    ) -> u16 {
        let band_max = band.max();
        if z > band_max {
            self.layer_tier_overflows.push(LayerTierOverflowRecord {
                key,
                band,
                z_base,
                attempted_z: z,
                clamped_z: band_max,
            });
            band_max
        } else {
            z
        }
    }

    fn clamp_z_for_base(&mut self, key: u64, z_base: u16, z: u16) -> u16 {
        self.clamp_z_for_guard(key, z_base, unbound_abi::LayerTier::classify(z_base), z)
    }

    fn clamp_hit_z_for_guard(
        &mut self,
        key: u64,
        z_base: u16,
        band: unbound_abi::LayerTier,
        z: u32,
    ) -> u32 {
        let band_max = band.max();
        if z > u32::from(band_max) {
            self.layer_tier_overflows.push(LayerTierOverflowRecord {
                key,
                band,
                z_base,
                attempted_z: u16::try_from(z).unwrap_or(u16::MAX),
                clamped_z: band_max,
            });
            u32::from(band_max)
        } else {
            z
        }
    }

    fn clamp_hit_z_for_base(&mut self, key: u64, z_base: u16, z: u32) -> u32 {
        self.clamp_hit_z_for_guard(key, z_base, unbound_abi::LayerTier::classify(z_base), z)
    }

    #[must_use]
    pub const fn focus_tree(&self) -> &FocusTree {
        &self.focus_tree
    }

    #[must_use]
    pub fn focus_tree_mut(&mut self) -> &mut FocusTree {
        &mut self.focus_tree
    }

    pub fn begin_focus_scope(&mut self, scope: FocusScope) {
        self.focus_tree.begin_scope(scope);
    }

    pub fn record_self_focusable_scope_rect(&mut self, scope: FocusScope, rect: Rect) {
        if !scope.self_focusable {
            return;
        }
        let key = scope.id.as_focus_id().raw();
        if key == 0 {
            return;
        }
        let focus_band = if let Some((_, band)) = self.active_z_guard {
            band
        } else {
            unbound_abi::LayerTier::Flow
        };
        let z_outer = focus_band.max();
        let z_inner = z_outer.saturating_sub(1);
        let focus_ctx = FocusAdornerContext {
            scroll_clip: self.active_scroll_clip(),
            active_clip_idx: self.clip_stack.last().map(|entry| entry.index),
            active_transform_idx: self.transform_stack.last().map(|entry| entry.index),
            active_transform: self.transform_stack.last().map(|entry| entry.visual_affine),
            z_inner,
            z_outer,
            opacity: self.current_opacity(),
        };
        self.self_focusable_scope_adorners
            .insert(key, (rect, focus_ctx));
    }

    pub fn apply_self_focusable_scope_adorner_fallback(
        &mut self,
        focused_id: FocusId,
        show_focus_ring: bool,
        base_radius: f32,
    ) -> bool {
        if !show_focus_ring || self.focus_visual_policy == FocusVisualPolicy::Never {
            return false;
        }
        let key = focused_id.raw();
        if key == 0 || self.focus_adorner_spans.contains_key(&key) {
            return false;
        }
        if self.focus_tree.text_input_mode(focused_id).is_active() {
            return false;
        }
        let Some(&(rect, focus_ctx)) = self.self_focusable_scope_adorners.get(&key) else {
            return false;
        };
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return false;
        }
        let mut adorner_prims = build_focus_adorner_primitives_in_context(
            FocusVisualSpec::new(rect, base_radius),
            focus_ctx,
            self.outline_metrics,
            self.corner_context,
            self.viewport,
        );
        let opaque_surface = self.opaque_surface_depth > 0;
        for prim in &mut adorner_prims {
            apply_opaque_surface_flag_to(prim, opaque_surface);
        }
        let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
        self.primitives.extend(adorner_prims);
        let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
        self.focus_adorner_contexts.insert(key, focus_ctx);
        self.focus_adorner_spans.insert(key, (a_start, a_end));
        true
    }

    pub fn apply_focus_node_adorner_fallback(
        &mut self,
        focused_id: FocusId,
        show_focus_ring: bool,
        base_radius: f32,
    ) -> bool {
        if !show_focus_ring || self.focus_visual_policy == FocusVisualPolicy::Never {
            return false;
        }
        let key = focused_id.raw();
        if key == 0 || self.focus_adorner_spans.contains_key(&key) {
            return false;
        }
        if self.focus_tree.text_input_mode(focused_id).is_active() {
            return false;
        }
        let Some(&(rect, focus_ctx)) = self.focusable_node_adorners.get(&key) else {
            return false;
        };
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return false;
        }
        let mut adorner_prims = build_focus_adorner_primitives_in_context(
            FocusVisualSpec::new(rect, base_radius),
            focus_ctx,
            self.outline_metrics,
            self.corner_context,
            self.viewport,
        );
        let opaque_surface = self.opaque_surface_depth > 0;
        for prim in &mut adorner_prims {
            apply_opaque_surface_flag_to(prim, opaque_surface);
        }
        let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
        self.primitives.extend(adorner_prims);
        let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
        self.focus_adorner_contexts.insert(key, focus_ctx);
        self.focus_adorner_spans.insert(key, (a_start, a_end));
        true
    }

    #[must_use]
    pub fn focusable_node_rects(&self) -> Vec<(FocusId, [f32; 4])> {
        let mut out = Vec::with_capacity(
            self.focusable_node_adorners.len() + self.self_focusable_scope_adorners.len(),
        );
        for (&key, &(rect, ctx)) in &self.focusable_node_adorners {
            let world_rect = match ctx.active_transform {
                Some(affine) => affine.transform_rect_bounds(&rect),
                None => rect,
            };
            if world_rect.size.x > 0.0 && world_rect.size.y > 0.0 {
                out.push((
                    FocusId::new(key),
                    [
                        world_rect.origin.x,
                        world_rect.origin.y,
                        world_rect.size.x,
                        world_rect.size.y,
                    ],
                ));
            }
        }
        for (&key, &(rect, ctx)) in &self.self_focusable_scope_adorners {
            if self.focusable_node_adorners.contains_key(&key) {
                continue;
            }
            let world_rect = match ctx.active_transform {
                Some(affine) => affine.transform_rect_bounds(&rect),
                None => rect,
            };
            if world_rect.size.x > 0.0 && world_rect.size.y > 0.0 {
                out.push((
                    FocusId::new(key),
                    [
                        world_rect.origin.x,
                        world_rect.origin.y,
                        world_rect.size.x,
                        world_rect.size.y,
                    ],
                ));
            }
        }
        out
    }

    pub fn end_focus_scope(&mut self) {
        self.focus_tree.end_scope();
    }

    pub fn push_focus_node(&mut self, node: FocusNode) {
        if self.in_redaction_scope() {
            return;
        }
        self.focus_tree.push_node(node);
    }

    fn replay_focus_emits(
        &mut self,
        owner_key: Option<u64>,
        emits: impl IntoIterator<Item = FocusEmit>,
    ) {
        let mut open_depth: usize = 0;
        for emit in emits {
            match emit {
                FocusEmit::BeginScope(scope) => {
                    if let Some(owner) = owner_key {
                        let scope_raw = scope.id.as_focus_id().raw();
                        if scope_raw != 0 {
                            self.hit_owners.push((scope_raw, owner));
                        }
                    }
                    self.focus_tree.begin_scope(scope);
                    open_depth = open_depth.saturating_add(1);
                }
                FocusEmit::EndScope => {
                    if open_depth > 0 {
                        self.focus_tree.end_scope();
                        open_depth -= 1;
                    }
                }
                FocusEmit::Node(node) => {
                    if let Some(owner) = owner_key {
                        let node_raw = node.id.raw();
                        if node_raw != 0 {
                            self.hit_owners.push((node_raw, owner));
                        }
                    }
                    self.focus_tree.push_node(node);
                }
            }
        }
        for _ in 0..open_depth {
            self.focus_tree.end_scope();
        }
    }

    fn clear_frame_buffers(&mut self) {
        self.primitives.clear();
        self.canvas_primitives.clear();
        self.canvas_primitive_count = 0;
        self.canvas_node_spans.clear();
        self.transforms.clear();
        self.clips.clear();
        self.payloads.clear();
        self.inspector_params.clear();
        self.regions.clear();
        self.hit_owners.clear();
        self.overlay_hit_owners.clear();
        self.focus_tree.clear();
        self.scroll_areas.clear();
        self.node_spans.clear();
        self.backdrops.clear();
        self.backdrop_surface_bindings.clear();
        self.clip_stack.clear();
        self.container_stack.clear();
        self.top_scroll_clip = None;
        self.focus_adorner_spans.clear();
        self.focus_adorner_contexts.clear();
        self.self_focusable_scope_adorners.clear();
        self.focusable_node_adorners.clear();
        self.transform_stack.clear();
        self.opacity_stack.clear();
        self.viewport = None;
        self.overlay_z_floor = 0;
        self.overlay_z_alloc.clear();
        self.next_window_overlay_slot = 0;
        self.overlay_surface_audits.clear();
        self.next_popup_slot = 0;
        self.next_modal_slot = 0;
        self.next_topmost_slot = 0;
        self.toast_tier_rects.clear();
        self.active_z_guard = None;
        self.layer_tier_overflows.clear();
        self.opaque_surface_depth = 0;
        self.redaction_stack.clear();
        self.semantic_nodes.clear();
    }

    pub fn reset(&mut self, root: u64) {
        self.clear_frame_buffers();
        self.prev_semantic_nodes.clear();
        self.semantic_key_added_this_frame = false;
        self.semantic_hierarchy_initialized = false;
        self.semantics.reset(root);
        if self.semantics.get(root).is_none() {
            self.semantics.upsert(
                root,
                A11yNode::new(accesskit::Role::Window, String::new(), Rect::ZERO),
            );
        }
    }

    pub fn end_semantic_frame(&mut self) {
        let _ = self.semantics.end_frame();
    }

    pub fn begin_frame(&mut self, root: u64) {
        self.clear_frame_buffers();
        self.semantic_key_added_this_frame = false;
        if self.semantics.root() != root {
            self.prev_semantic_nodes.clear();
            self.semantic_hierarchy_initialized = false;
        }
        self.semantics.begin_frame(root);
    }

    pub fn upsert_semantic(&mut self, key: u64, node: A11yNode) {
        if self.semantic_nodes.insert(key) && !self.prev_semantic_nodes.contains(&key) {
            self.semantic_key_added_this_frame = true;
        }
        self.semantics.upsert(key, node);
    }

    #[must_use]
    pub fn has_semantic_node(&self, key: u64) -> bool {
        self.semantic_nodes.contains(&key)
    }

    pub fn rebuild_semantic_hierarchy_if_needed(
        &mut self,
        world: &UiWorld,
        topology_changed: bool,
    ) -> bool {
        let semantic_set_changed = self.semantic_key_added_this_frame
            || self.semantic_nodes.len() != self.prev_semantic_nodes.len();
        if self.semantic_hierarchy_initialized && !topology_changed && !semantic_set_changed {
            return false;
        }
        self.rebuild_semantic_hierarchy(world);
        true
    }

    pub fn rebuild_semantic_hierarchy(&mut self, world: &UiWorld) {
        if self.semantics.is_empty() {
            return;
        }
        let root = self.semantics.root();
        let mut links = std::mem::take(&mut self.sem_links_scratch);
        links.clear();
        self.collect_semantic_links(world, world.root(), root, &mut links);
        if links.is_empty() {
            self.sem_links_scratch = links;
            self.prev_semantic_nodes.clear();
            self.prev_semantic_nodes
                .extend(self.semantic_nodes.iter().copied());
            self.semantic_key_added_this_frame = false;
            self.semantic_hierarchy_initialized = true;
            return;
        }
        self.sem_index_scratch.clear();
        for (_, children) in &mut self.sem_groups_scratch {
            children.clear();
        }
        let mut group_count = 0usize;
        for &(child, parent) in &links {
            let index = match self.sem_index_scratch.get(&parent) {
                Some(&index) => index,
                None => {
                    let index = group_count;
                    if index < self.sem_groups_scratch.len() {
                        self.sem_groups_scratch[index].0 = parent;
                        self.sem_groups_scratch[index].1.clear();
                    } else {
                        self.sem_groups_scratch.push((parent, Vec::new()));
                    }
                    self.sem_index_scratch.insert(parent, index);
                    group_count += 1;
                    index
                }
            };
            self.sem_groups_scratch[index].1.push(child);
        }
        self.sem_moved_scratch.clear();
        for (_, children) in &self.sem_groups_scratch[..group_count] {
            self.sem_moved_scratch.extend(children.iter().copied());
        }
        for idx in 0..group_count {
            let parent = self.sem_groups_scratch[idx].0;
            self.sem_seen_extra_scratch.clear();
            self.sem_existing_scratch.clear();
            self.sem_existing_scratch
                .extend_from_slice(self.semantics.children_of(parent));
            let children = &mut self.sem_groups_scratch[idx].1;
            for &child in &self.sem_existing_scratch {
                if !self.sem_moved_scratch.contains(&child)
                    && self.semantics.is_frame_alive(child)
                    && self.semantics.get(child).is_some()
                    && self.sem_seen_extra_scratch.insert(child)
                {
                    children.push(child);
                }
            }
            self.semantics.set_children(parent, children);
        }
        self.sem_links_scratch = links;
        self.prev_semantic_nodes.clear();
        self.prev_semantic_nodes
            .extend(self.semantic_nodes.iter().copied());
        self.semantic_key_added_this_frame = false;
        self.semantic_hierarchy_initialized = true;
    }

    fn collect_semantic_links(
        &self,
        world: &UiWorld,
        id: NodeId,
        ancestor: u64,
        links: &mut Vec<(u64, u64)>,
    ) {
        for child in world.children(id) {
            let Some(data) = world.get(child) else {
                continue;
            };
            let key = data.desc.key;
            if key == self.semantics.root() {
                self.collect_semantic_links(world, child, ancestor, links);
                continue;
            }
            if self.has_semantic_node(key) {
                links.push((key, ancestor));
                self.collect_semantic_links(world, child, key, links);
            } else {
                self.collect_semantic_links(world, child, ancestor, links);
            }
        }
    }

    pub fn push_clip(&mut self, node: GpuClipNode, world_bounds: Rect) -> u32 {
        self.push_clip_with_kind(node, world_bounds, ClipKind::Layout)
    }

    pub fn push_scroll_clip(&mut self, node: GpuClipNode, world_bounds: Rect) -> u32 {
        self.push_clip_with_kind(node, world_bounds, ClipKind::ScrollViewport)
    }

    pub fn push_visual_clip(&mut self, node: GpuClipNode, world_bounds: Rect) -> u32 {
        self.push_clip_internal(node, world_bounds, ClipKind::Layout, false)
    }

    pub fn push_clip_with_kind(
        &mut self,
        node: GpuClipNode,
        world_bounds: Rect,
        kind: ClipKind,
    ) -> u32 {
        self.push_clip_internal(node, world_bounds, kind, true)
    }

    fn push_clip_internal(
        &mut self,
        mut node: GpuClipNode,
        world_bounds: Rect,
        kind: ClipKind,
        affects_hit: bool,
    ) -> u32 {
        apply_corner_to_clip(&mut node, self.corner_context);
        let mut bounds = world_bounds;
        if let Some(entry) = self.transform_stack.last().copied() {
            node = transform_clip_node(node, &entry.visual_affine);
            bounds = entry.visual_affine.transform_rect_bounds(&bounds);
        }
        let parent_hit_bounds = self.clip_stack.last().and_then(|entry| entry.hit_bounds);
        let hit_bounds = if affects_hit {
            let own_hit = match self
                .transform_stack
                .last()
                .and_then(|entry| entry.hit_affine)
            {
                Some(affine) => affine.transform_rect_bounds(&world_bounds),
                None => world_bounds,
            };
            Some(match parent_hit_bounds {
                Some(parent) => own_hit.intersect(&parent),
                None => own_hit,
            })
        } else {
            parent_hit_bounds
        };
        if let Some(&parent_entry) = self.clip_stack.last() {
            let parent_idx = parent_entry.index;
            let parent_bounds = parent_entry.bounds;
            bounds = bounds.intersect(&parent_bounds);
            let [min_x, min_y, max_x, max_y] = node.aabb_clip;
            let own = Rect::new(
                min_x,
                min_y,
                (max_x - min_x).max(0.0),
                (max_y - min_y).max(0.0),
            );
            let folded = own.intersect(&bounds);
            node.aabb_clip = [
                folded.min().x,
                folded.min().y,
                folded.max().x,
                folded.max().y,
            ];
            if let Some(parent) = self.clips.get(parent_idx as usize) {
                node.rounded_clip_1 = parent.rounded_clip_0;
                node.radii_1 = parent.radii_0;
                node.corner_n[1] = parent.corner_n[0];
                let kept_rect = center_half_rect(node.rounded_clip_1);
                let dropped_rect = center_half_rect(parent.rounded_clip_1);
                let kept_radii = node.radii_1.map(f16_to_f32);
                let dropped_radii = parent.radii_1.map(f16_to_f32);
                node.radii_1 =
                    project_rounded_radii(kept_rect, kept_radii, dropped_rect, dropped_radii)
                        .map(f32_to_f16);
            }
        }
        let index = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        self.clips.push(node);
        self.clip_stack.push(ClipStackEntry {
            index,
            bounds,
            hit_bounds,
            kind,
        });
        if kind == ClipKind::ScrollViewport {
            self.top_scroll_clip = Some((index, bounds));
        }
        index
    }

    #[must_use]
    pub const fn active_scroll_clip(&self) -> Option<(u32, Rect)> {
        self.top_scroll_clip
    }

    pub fn pop_clip(&mut self) {
        if matches!(
            self.clip_stack.pop(),
            Some(entry) if entry.kind == ClipKind::ScrollViewport
        ) {
            self.top_scroll_clip = self
                .clip_stack
                .iter()
                .rev()
                .find(|entry| entry.kind == ClipKind::ScrollViewport)
                .map(|entry| (entry.index, entry.bounds));
        }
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

    pub fn push_container_corner_scaled(
        &mut self,
        rect: Rect,
        scaled_radii: [f32; 4],
        corner_n: f32,
    ) -> ContainerCornerScope {
        let scope = ContainerCornerScope {
            rect,
            scaled_radii,
            corner_n,
        };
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
    pub fn container_corner_guard(
        &mut self,
        rect: Rect,
        base_radii: [f32; 4],
    ) -> ContainerCornerGuard<'_> {
        let _ = self.push_container_corner(rect, base_radii);
        ContainerCornerGuard { collector: self }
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

    pub fn apply_concentric_inner_to_primitive(
        &self,
        prim: &mut GpuPrimitiveInstance,
        fallback_base_radii: [f32; 4],
    ) {
        apply_corner_to_primitive_in_scope(
            prim,
            self.corner_context,
            self.current_container_corner()
                .map(|scope| (scope, fallback_base_radii)),
        );
    }

    fn settle_primitives_with_concentric(
        &mut self,
        primitives: &mut [GpuPrimitiveInstance],
        fallbacks: &[(usize, [f32; 4])],
        outer: Option<(Rect, [f32; 4])>,
        apply_default_corner: bool,
    ) {
        if fallbacks.is_empty() {
            if apply_default_corner {
                let corner_ctx = self.corner_context;
                for primitive in primitives {
                    apply_corner_to_primitive(primitive, corner_ctx);
                }
            }
            return;
        }
        let apply_in_scope = |collector: &Self, prims: &mut [GpuPrimitiveInstance]| {
            if !apply_default_corner {
                for &(idx, fallback) in fallbacks {
                    if let Some(primitive) = prims.get_mut(idx) {
                        collector.apply_concentric_inner_to_primitive(primitive, fallback);
                    }
                }
                return;
            }
            let corner_ctx = collector.corner_context;
            let mut sorted: smallvec::SmallVec<[(usize, [f32; 4]); 8]> =
                fallbacks.iter().copied().collect();
            sorted.sort_unstable_by_key(|&(i, _)| i);
            let mut cursor = 0usize;
            for (idx, primitive) in prims.iter_mut().enumerate() {
                while cursor < sorted.len() && sorted[cursor].0 < idx {
                    cursor += 1;
                }
                if cursor < sorted.len() && sorted[cursor].0 == idx {
                    collector.apply_concentric_inner_to_primitive(primitive, sorted[cursor].1);
                    cursor += 1;
                } else {
                    apply_corner_to_primitive(primitive, corner_ctx);
                }
            }
        };
        if let Some((outer_rect, outer_base_radii)) = outer {
            self.with_container_corner(outer_rect, outer_base_radii, |c| {
                apply_in_scope(c, primitives);
            });
        } else {
            apply_in_scope(self, primitives);
        }
    }

    pub fn push_transform(&mut self, transform: GpuTransform) -> u32 {
        self.push_transform_internal(transform, true)
    }

    pub fn push_visual_transform(&mut self, transform: GpuTransform) -> u32 {
        self.push_transform_internal(transform, false)
    }

    fn push_transform_internal(&mut self, transform: GpuTransform, affects_hit: bool) -> u32 {
        if self.transforms.is_empty() {
            self.transforms.push(GpuTransform::IDENTITY);
        }
        let flags = transform.flags;
        let local_affine = transform.to_affine();
        let parent = self.transform_stack.last().copied();
        let visual_affine = if let Some(parent_entry) = parent {
            parent_entry.visual_affine.then(&local_affine)
        } else {
            local_affine
        };
        let parent_hit = parent.and_then(|entry| entry.hit_affine);
        let hit_affine = if affects_hit {
            Some(match parent_hit {
                Some(parent_affine) => parent_affine.then(&local_affine),
                None => local_affine,
            })
        } else {
            parent_hit
        };
        let mut gpu = GpuTransform::from_affine(visual_affine);
        gpu.flags = flags;
        let index = u32::try_from(self.transforms.len()).unwrap_or(CLIP_NONE - 1);
        self.transforms.push(gpu);
        self.transform_stack.push(TransformStackEntry {
            index,
            visual_affine,
            hit_affine,
        });
        index
    }

    pub fn pop_transform(&mut self) {
        self.transform_stack.pop();
    }

    pub fn push_opacity(&mut self, opacity: f32) {
        let local = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let parent = self.current_opacity();
        self.opacity_stack.push((parent * local).clamp(0.0, 1.0));
    }

    pub fn pop_opacity(&mut self) {
        self.opacity_stack.pop();
    }

    #[must_use]
    pub fn current_opacity(&self) -> f32 {
        self.opacity_stack.last().copied().unwrap_or(1.0)
    }

    #[inline]
    #[must_use]
    pub const fn in_opaque_surface_scope(&self) -> bool {
        self.opaque_surface_depth > 0
    }

    #[inline]
    pub fn push_opaque_surface(&mut self) {
        self.opaque_surface_depth = self.opaque_surface_depth.saturating_add(1);
    }

    #[inline]
    pub fn pop_opaque_surface(&mut self) {
        self.opaque_surface_depth = self.opaque_surface_depth.saturating_sub(1);
    }

    pub fn with_opaque_surface<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let guard = OpaqueSurfaceScopeGuard {
            prev_depth: self.opaque_surface_depth,
            collector: self,
        };
        guard.collector.opaque_surface_depth = guard.prev_depth.saturating_add(1);
        f(guard.collector)
    }

    #[inline]
    #[must_use]
    pub fn in_redaction_scope(&self) -> bool {
        !self.redaction_stack.is_empty()
    }

    #[inline]
    #[must_use]
    pub fn active_redaction(&self) -> Option<RedactionMode> {
        self.redaction_stack.last().copied()
    }

    #[inline]
    pub fn push_redaction(&mut self, mode: RedactionMode) {
        self.redaction_stack.push(mode);
    }

    #[inline]
    pub fn pop_redaction(&mut self) {
        self.redaction_stack.pop();
    }

    pub fn with_redaction<R>(&mut self, mode: RedactionMode, f: impl FnOnce(&mut Self) -> R) -> R {
        let prev_len = self.redaction_stack.len();
        self.redaction_stack.push(mode);
        let guard = RedactionScopeGuard {
            collector: self,
            prev_len,
        };
        f(guard.collector)
    }

    #[must_use]
    pub fn active_offset(&self) -> Vec2 {
        self.transform_stack
            .last()
            .and_then(|entry| entry.hit_affine)
            .map_or(Vec2::ZERO, |affine| Vec2::new(affine.tx, affine.ty))
    }

    #[must_use]
    pub fn active_transform(&self) -> unbound_math::Affine2 {
        self.transform_stack
            .last()
            .map_or(unbound_math::Affine2::IDENTITY, |entry| entry.visual_affine)
    }

    pub fn push_with_capacity(
        &mut self,
        key: u64,
        mut output: WidgetOutput,
        reserved_slots: usize,
    ) {
        let target = if output.primitives.len() > reserved_slots {
            output.primitives.len().next_power_of_two()
        } else {
            reserved_slots
        };
        output
            .primitives
            .resize_with(target, GpuPrimitiveInstance::default);
        self.push(key, output);
    }

    pub fn register_scroll_area(&mut self, mut desc: ScrollableArea) {
        if let Some((z_base, _band)) = self.active_z_guard {
            if desc.layer == crate::scroll::SCROLL_LAYER
                && z_base > unbound_abi::LayerTier::FLOW_MAX
            {
                desc.layer = unbound_input::HitLayer::from_z(z_base);
            }
            if desc.z == 0 {
                desc.z = z_base;
            }
        }
        if !desc.layer.is_above_flow() {
            if let Some(affine) = self
                .transform_stack
                .last()
                .and_then(|entry| entry.hit_affine)
            {
                desc.viewport = affine.transform_rect_bounds(&desc.viewport);
                if let Some(host) = desc.scrollbar_host_rect {
                    desc.scrollbar_host_rect = Some(affine.transform_rect_bounds(&host));
                }
            }
            if desc.clip_idx == CLIP_NONE {
                if let Some(entry) = self.clip_stack.last().copied() {
                    let clip_idx = entry.index;
                    desc.clip_idx = clip_idx;
                }
            }
        }
        self.scroll_areas.push(desc);
    }

    pub fn take_scroll_areas(&mut self) -> Vec<ScrollableArea> {
        std::mem::take(&mut self.scroll_areas)
    }

    pub fn append_scene(
        &mut self,
        primitives: &[GpuPrimitiveInstance],
        transforms: &[GpuTransform],
        clips: &[GpuClipNode],
        payloads: &[GpuPayload],
    ) {
        let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        let transform_base = u32::try_from(self.transforms.len()).unwrap_or(u32::MAX);
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(u32::MAX);
        let corner = self.corner_context;
        let opaque_surface = self.opaque_surface_depth > 0;
        self.primitives.extend(primitives.iter().map(|primitive| {
            let mut primitive = *primitive;
            apply_corner_to_primitive(&mut primitive, corner);
            apply_opaque_surface_flag_to(&mut primitive, opaque_surface);
            primitive.extra_payload_idx = primitive.extra_payload_idx.saturating_add(payload_base);
            let animated = primitive.transform_idx & TRANSFORM_ANIMATED_BIT;
            let index = (primitive.transform_idx & TRANSFORM_INDEX_MASK)
                .saturating_add(transform_base)
                & TRANSFORM_INDEX_MASK;
            primitive.transform_idx = animated | index;
            if primitive.clip_idx != CLIP_NONE {
                primitive.clip_idx = primitive.clip_idx.saturating_add(clip_base);
            }
            primitive
        }));
        self.transforms.extend_from_slice(transforms);
        self.clips.extend(clips.iter().map(|clip| {
            let mut clip = *clip;
            apply_corner_to_clip(&mut clip, corner);
            clip
        }));
        self.payloads.extend_from_slice(payloads);
    }

    pub fn push_tiled_image(&mut self, key: u64, desc: &TiledImageDesc) {
        let (mut out, local_tf) = emit_tiled_image(desc);
        if out.primitives.is_empty() {
            return;
        }
        let has_viewport_clip = !out.clips.is_empty();
        if has_viewport_clip {
            let clip_node = out.clips[0];
            out.clips.clear();
            for prim in &mut out.primitives {
                prim.clip_idx = CLIP_NONE;
            }
            self.push_clip(clip_node, desc.viewport);
        }
        if let Some(affine) = local_tf {
            self.push_transform(GpuTransform::from_affine(affine));
        }
        self.push(key, out);
        if local_tf.is_some() {
            self.pop_transform();
        }
        if has_viewport_clip {
            self.pop_clip();
        }
    }

    pub fn push_marquee_overlay(
        &mut self,
        key: u64,
        marquee_viewport_rect: Rect,
        viewport_clip: Rect,
        accent: unbound_math::Color,
        z: f32,
    ) {
        let out = emit_marquee_overlay(marquee_viewport_rect, viewport_clip, accent, z);
        if !out.primitives.is_empty() {
            self.push(key, out);
        }
    }

    pub fn push_canvas_tile_layer(
        &mut self,
        key: u64,
        bounds: Rect,
        tiles: &[CanvasTileDraw],
        z_base: u16,
        clip: bool,
    ) {
        self.push_canvas_tile_layer_in_layer(key, bounds, tiles, z_base, clip, PassLayer::Ui);
    }

    pub fn push_canvas_tile_layer_in_layer(
        &mut self,
        key: u64,
        bounds: Rect,
        tiles: &[CanvasTileDraw],
        z_base: u16,
        clip: bool,
        pass_layer: PassLayer,
    ) {
        let out = emit_canvas_tile_layer_in_layer(bounds, tiles, z_base, clip, pass_layer, [0, 0]);
        if !out.primitives.is_empty() {
            self.push(key, out);
        }
    }

    #[must_use]
    pub fn active_clip_index(&self) -> u32 {
        self.clip_stack
            .last()
            .map_or(CLIP_NONE, |entry| entry.index)
    }

    #[must_use]
    pub fn active_transform_index(&self) -> u32 {
        self.transform_stack.last().map_or(0, |entry| entry.index)
    }

    #[must_use]
    pub fn active_opacity(&self) -> f32 {
        self.current_opacity()
    }

    #[must_use]
    pub const fn active_z_guard(&self) -> Option<(u16, unbound_abi::LayerTier)> {
        self.active_z_guard
    }

    #[expect(clippy::too_many_arguments)]
    pub fn patch_retained_slot(
        &mut self,
        span_key: u64,
        prim_range: (usize, usize),
        payload_range: (usize, usize),
        clip_idx: u32,
        transform_idx: u32,
        opacity: f32,
        z_guard: Option<(u16, unbound_abi::LayerTier)>,
        mut output: WidgetOutput,
    ) -> bool {
        if output.pass_layer != PassLayer::Ui
            || !output.surfaces.is_empty()
            || !output.transforms.is_empty()
            || !output.clips.is_empty()
            || !output.overlays.is_empty()
            || !output.inspector_params.is_empty()
            || output.focus_visual.is_some()
        {
            return false;
        }
        if prim_range.1 < prim_range.0
            || prim_range.1 > self.primitives.len()
            || payload_range.1 < payload_range.0
            || payload_range.1 > self.payloads.len()
        {
            return false;
        }
        if output.primitives.len() != (prim_range.1 - prim_range.0)
            || output.payloads.len() != (payload_range.1 - payload_range.0)
        {
            return false;
        }

        let concentric_outer = output.concentric_outer;
        self.settle_primitives_with_concentric(
            &mut output.primitives,
            &output.concentric_prim_fallbacks,
            concentric_outer,
            true,
        );
        self.apply_outset_outlines(&mut output, self.corner_context);
        if opacity < 0.9999 {
            for primitive in &mut output.primitives {
                let scaled = (primitive.opacity() * opacity).clamp(0.0, 1.0);
                primitive.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), scaled);
            }
        }
        if transform_idx != 0 {
            for primitive in &mut output.primitives {
                if primitive.transform_idx == 0 {
                    primitive.transform_idx = transform_idx;
                }
            }
        }
        if clip_idx != CLIP_NONE {
            for primitive in &mut output.primitives {
                if primitive.clip_idx == CLIP_NONE {
                    primitive.clip_idx = clip_idx;
                }
            }
        }
        if let Some((z_base, band)) = z_guard {
            for primitive in &mut output.primitives {
                let raw_z = primitive.depth_u16();
                let clamped_z = self.clamp_z_for_guard(span_key, z_base, band, raw_z);
                if clamped_z != raw_z {
                    primitive.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(clamped_z, primitive.opacity());
                }
            }
        }
        let payload_base = u32::try_from(payload_range.0).unwrap_or(u32::MAX);
        if payload_base != 0 {
            for primitive in &mut output.primitives {
                primitive.extra_payload_idx =
                    primitive.extra_payload_idx.saturating_add(payload_base);
            }
        }

        self.primitives[prim_range.0..prim_range.1].copy_from_slice(&output.primitives);
        self.payloads[payload_range.0..payload_range.1].copy_from_slice(&output.payloads);
        true
    }

    pub fn finalize_canvas_layer(&mut self) -> u32 {
        let canvas_count = u32::try_from(self.canvas_primitives.len()).unwrap_or(u32::MAX);
        self.canvas_primitive_count = canvas_count;
        if canvas_count == 0 {
            self.canvas_node_spans.clear();
            return 0;
        }
        for (start, end) in self.node_spans.values_mut() {
            *start = start.saturating_add(canvas_count);
            *end = end.saturating_add(canvas_count);
        }
        for (start, end) in self.focus_adorner_spans.values_mut() {
            *start = start.saturating_add(canvas_count);
            *end = end.saturating_add(canvas_count);
        }
        for (key, span) in self.canvas_node_spans.drain() {
            self.node_spans.insert(key, span);
        }
        let canvas_offset = canvas_count as usize;
        for binding in &mut self.backdrop_surface_bindings {
            if binding.is_canvas {
                binding.is_canvas = false;
            } else {
                binding.base_primitive_idx =
                    binding.base_primitive_idx.saturating_add(canvas_offset);
                if let Some(hl_idx) = binding.highlight_primitive_idx.as_mut() {
                    *hl_idx = hl_idx.saturating_add(canvas_offset);
                }
            }
        }
        let mut combined = core::mem::take(&mut self.canvas_primitives);
        combined.append(&mut self.primitives);
        self.primitives = combined;
        canvas_count
    }

    pub fn enforce_backdrop_tier_budget(&mut self) -> usize {
        let mut distinct_pos_z: Vec<u16> = self
            .backdrops
            .iter()
            .map(|b| b.z)
            .filter(|&z| z > 0)
            .collect();
        distinct_pos_z.sort_unstable();
        distinct_pos_z.dedup();
        if distinct_pos_z.len() <= unbound_gpu::MAX_BACKDROP_TIERS {
            return 0;
        }
        let max_allowed_z = distinct_pos_z[unbound_gpu::MAX_BACKDROP_TIERS - 1];
        for binding in self.backdrop_surface_bindings.drain(..) {
            let is_overflow = self
                .backdrops
                .get(binding.backdrop_idx)
                .is_some_and(|b| b.z > max_allowed_z);
            if !is_overflow {
                continue;
            }
            let fallback = unbound_theme::SurfaceRecipe::resolve(
                self.surface_context.theme,
                SurfaceStyle::Solid,
                binding.role,
                self.surface_context.system_transparency_enabled,
            );
            let new_opacity = (fallback.fill_opacity * binding.effective_opacity).clamp(0.0, 1.0);
            let target_prims = if binding.is_canvas {
                &mut self.canvas_primitives
            } else {
                &mut self.primitives
            };
            if let Some(base) = target_prims.get_mut(binding.base_primitive_idx) {
                if !binding.has_fill_override {
                    base.fill_token_or_uv = u32::from(fallback.fill_token.raw());
                }
                let z = base.depth_u16();
                base.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, new_opacity);
            }
            if let Some(hl_idx) = binding.highlight_primitive_idx
                && let Some(hl) = target_prims.get_mut(hl_idx)
            {
                let z = hl.depth_u16();
                hl.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 0.0);
            }
            if let Some(audit_idx) = binding.audit_idx
                && let Some(audit) = self.overlay_surface_audits.get_mut(audit_idx)
            {
                audit.resolved_fill_opacity =
                    (fallback.fill_opacity * binding.chrome_opacity).clamp(0.0, 1.0);
            }
        }
        let before = self.backdrops.len();
        self.backdrops.retain(|b| b.z <= max_allowed_z);
        before.saturating_sub(self.backdrops.len())
    }

    pub fn push(&mut self, key: u64, output: WidgetOutput) {
        self.push_with_owner(key, key, output);
    }

    #[expect(clippy::too_many_arguments)]
    #[inline]
    fn finalize_and_push_primitive(
        &mut self,
        mut primitive: GpuPrimitiveInstance,
        is_canvas: bool,
        span_key: u64,
        scale_opacity: bool,
        active_opacity: f32,
        local_transform_base: Option<u32>,
        active_transform_idx: Option<u32>,
        local_clip_base: Option<u32>,
        active_clip_idx: Option<u32>,
        z_guard: Option<(u16, unbound_abi::LayerTier)>,
        payload_base: u32,
        max_z: &mut u16,
    ) {
        let raw_z = primitive.depth_u16();
        let final_z = if let Some((z_base, band)) = z_guard {
            self.clamp_z_for_guard(span_key, z_base, band, raw_z)
        } else {
            raw_z
        };
        if scale_opacity {
            let scaled = (primitive.opacity() * active_opacity).clamp(0.0, 1.0);
            primitive.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(final_z, scaled);
        } else if final_z != raw_z {
            primitive.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(final_z, primitive.opacity());
        }
        if final_z > *max_z {
            *max_z = final_z;
        }

        if let Some(base) = local_transform_base {
            let raw_idx = primitive.transform_index();
            if raw_idx != 0 {
                let anim_bit = primitive.transform_idx & unbound_gpu::TRANSFORM_ANIMATED_BIT;
                let mapped =
                    base.saturating_add(raw_idx - 1) & unbound_gpu::data::TRANSFORM_INDEX_MASK;
                primitive.transform_idx = anim_bit | mapped;
            } else if let Some(transform_idx) = active_transform_idx {
                primitive.transform_idx = transform_idx;
            }
        } else if let Some(transform_idx) =
            active_transform_idx.filter(|_| primitive.transform_idx == 0)
        {
            primitive.transform_idx = transform_idx;
        }

        if primitive.clip_idx == CLIP_NONE {
            if let Some(clip_idx) = active_clip_idx {
                primitive.clip_idx = clip_idx;
            }
        } else if let Some(clip_base) = local_clip_base {
            primitive.clip_idx = primitive.clip_idx.saturating_add(clip_base);
        }

        if payload_base != 0 {
            primitive.extra_payload_idx = primitive.extra_payload_idx.saturating_add(payload_base);
        }

        apply_opaque_surface_flag_to(&mut primitive, self.opaque_surface_depth > 0);

        if is_canvas {
            self.canvas_primitives.push(primitive);
        } else {
            self.primitives.push(primitive);
        }
    }

    pub fn push_with_owner(&mut self, span_key: u64, owner_key: u64, mut output: WidgetOutput) {
        if let Some(mode) = self.active_redaction() {
            redact_widget_output(&mut output, mode, RedactionConfig::default());
        }
        let active_opacity = self.current_opacity();
        let scale_opacity = active_opacity < 0.9999;
        let active_transform = self
            .transform_stack
            .last()
            .map(|entry| (entry.index, entry.visual_affine));
        let active_transform_idx = active_transform.map(|(idx, _)| idx);

        let local_transform_base = if output.transforms.is_empty() {
            None
        } else {
            if self.transforms.is_empty() {
                self.transforms.push(GpuTransform::IDENTITY);
            }
            let base = u32::try_from(self.transforms.len()).unwrap_or(u32::MAX);
            for local_tf in &output.transforms {
                let composed = if let Some((_, parent_affine)) = active_transform {
                    let mut gpu =
                        GpuTransform::from_affine(parent_affine.then(&local_tf.to_affine()));
                    gpu.flags = local_tf.flags;
                    gpu
                } else {
                    *local_tf
                };
                self.transforms.push(composed);
            }
            Some(base)
        };
        if let Some((_, affine)) = active_transform {
            if let Some(node) = output.a11y.as_mut() {
                node.bounds = affine.transform_rect_bounds(&node.bounds);
            }
        }

        let active_clip = self
            .clip_stack
            .last()
            .copied()
            .map(|entry| (entry.index, entry.bounds));
        let active_clip_idx = active_clip.map(|(idx, _)| idx);
        let local_clip_base = if output.clips.is_empty() {
            None
        } else {
            let base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            let outer = active_clip
                .filter(|&(idx, _)| idx != CLIP_NONE)
                .and_then(|(idx, _)| self.clips.get(idx as usize).copied());
            for local_clip in &output.clips {
                let mut local_clip = *local_clip;
                apply_corner_to_clip(&mut local_clip, self.corner_context);
                let transformed = match active_transform {
                    Some((_, affine)) => transform_clip_node(local_clip, &affine),
                    None => local_clip,
                };
                let merged = match outer {
                    Some(ref outer_node) => intersect_clip_nodes(outer_node, &transformed),
                    None => transformed,
                };
                self.clips.push(merged);
            }
            Some(base)
        };

        if let Some((_, clip_rect)) = active_clip {
            if let Some(node) = output.a11y.as_mut() {
                node.bounds = node.bounds.intersect(&clip_rect);
            }
        }

        let z_guard = self.active_z_guard;
        if let Some((z_base, band)) = z_guard {
            if let Some(hit) = output.hit.as_mut() {
                hit.z = self.clamp_hit_z_for_guard(hit.node, z_base, band, hit.z);
            }
            for sub_hit in &mut output.sub_hits {
                sub_hit.z = self.clamp_hit_z_for_guard(sub_hit.node, z_base, band, sub_hit.z);
            }
        }

        if let Some(hit) = output.hit.as_mut() {
            apply_corner_to_hit(hit, self.corner_context);
            self.scope_hit(hit);
            self.hit_owners.push((hit.node, owner_key));
        }
        for sub_hit in &mut output.sub_hits {
            apply_corner_to_hit(sub_hit, self.corner_context);
            self.scope_hit(sub_hit);
            self.hit_owners.push((sub_hit.node, owner_key));
        }

        let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        let corner_ctx = self.corner_context;
        let apply_corner = !is_identity_corner_context(corner_ctx);
        let is_canvas = output.pass_layer == PassLayer::Canvas;
        let expected_additional = output.primitives.len() + output.surfaces.len() * 2;
        let start = if is_canvas {
            self.canvas_primitives.reserve(expected_additional);
            u32::try_from(self.canvas_primitives.len()).unwrap_or(u32::MAX)
        } else {
            self.primitives.reserve(expected_additional);
            u32::try_from(self.primitives.len()).unwrap_or(u32::MAX)
        };

        let mut max_z: u16 = 0;

        let concentric_outer = if output.concentric_prim_fallbacks.is_empty() {
            None
        } else {
            output.concentric_outer.or_else(|| {
                output
                    .surfaces
                    .iter()
                    .find(|c| c.role == SurfaceRole::Overlay)
                    .or_else(|| output.surfaces.first())
                    .map(|c| (c.rect, c.corner_radii))
            })
        };
        if !output.surfaces.is_empty() {
            for mut chrome in output.surfaces.drain(..) {
                if chrome.node == 0 {
                    chrome.node = owner_key;
                }
                let resolved = chrome.resolve(self.surface_context);
                let mut audit_idx = None;
                if chrome.role == SurfaceRole::Overlay
                    && chrome.rect.width() > 0.0
                    && chrome.rect.height() > 0.0
                    && let Some(bg) = resolved.primitives.iter().find(|p| {
                        p.prim_type() == unbound_gpu::PrimType::RoundedRect
                            && p.fill_token_or_uv != 0
                    })
                {
                    let visible_in_clip = self
                        .clip_stack
                        .last()
                        .is_none_or(|entry| chrome.rect.intersects(&entry.bounds));
                    if visible_in_clip {
                        audit_idx = Some(self.overlay_surface_audits.len());
                        self.overlay_surface_audits.push(OverlaySurfaceAuditRecord {
                            node: chrome.node,
                            rect: chrome.rect,
                            resolved_fill_opacity: bg.opacity(),
                            z: bg.depth_u16(),
                        });
                    }
                }
                let prim_start = if is_canvas {
                    self.canvas_primitives.len()
                } else {
                    self.primitives.len()
                };
                let prim_count = resolved.primitives.len();
                for primitive in resolved.primitives {
                    self.finalize_and_push_primitive(
                        primitive,
                        is_canvas,
                        span_key,
                        scale_opacity,
                        active_opacity,
                        local_transform_base,
                        active_transform_idx,
                        local_clip_base,
                        active_clip_idx,
                        z_guard,
                        payload_base,
                        &mut max_z,
                    );
                }
                if let Some(idx) = audit_idx {
                    let slice = if is_canvas {
                        &self.canvas_primitives[prim_start..prim_start + prim_count]
                    } else {
                        &self.primitives[prim_start..prim_start + prim_count]
                    };
                    if let Some(emitted_bg) = slice.iter().find(|p| {
                        p.prim_type() == unbound_gpu::PrimType::RoundedRect
                            && p.fill_token_or_uv != 0
                    }) && let Some(rec) = self.overlay_surface_audits.get_mut(idx)
                    {
                        rec.z = emitted_bg.depth_u16();
                    }
                }
                if let Some(backdrop) = resolved.backdrop {
                    let prev_bd_len = self.backdrops.len();
                    self.push_resolved_backdrop(backdrop);
                    if self.backdrops.len() > prev_bd_len && prim_count > 0 {
                        let chrome_opacity = if chrome.opacity.is_finite() {
                            chrome.opacity.clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let effective_opacity = if scale_opacity {
                            (chrome_opacity * active_opacity).clamp(0.0, 1.0)
                        } else {
                            chrome_opacity
                        };
                        self.backdrop_surface_bindings.push(BackdropSurfaceBinding {
                            base_primitive_idx: prim_start,
                            highlight_primitive_idx: (prim_count > 1).then_some(prim_start + 1),
                            audit_idx,
                            is_canvas,
                            role: chrome.role,
                            has_fill_override: chrome.fill_override.is_some(),
                            chrome_opacity,
                            effective_opacity,
                            backdrop_idx: prev_bd_len,
                        });
                    }
                }
            }
        }

        self.settle_primitives_with_concentric(
            &mut output.primitives,
            &output.concentric_prim_fallbacks,
            concentric_outer,
            apply_corner,
        );
        self.apply_outset_outlines(&mut output, corner_ctx);
        for primitive in output.primitives {
            self.finalize_and_push_primitive(
                primitive,
                is_canvas,
                span_key,
                scale_opacity,
                active_opacity,
                local_transform_base,
                active_transform_idx,
                local_clip_base,
                active_clip_idx,
                z_guard,
                payload_base,
                &mut max_z,
            );
        }

        if is_canvas {
            let end = u32::try_from(self.canvas_primitives.len()).unwrap_or(u32::MAX);
            if end > start || !self.canvas_node_spans.contains_key(&span_key) {
                self.canvas_node_spans.insert(span_key, (start, end));
            }
        } else {
            let end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
            if end > start || !self.node_spans.contains_key(&span_key) {
                self.node_spans.insert(span_key, (start, end));
            }
        }

        if output.focusable || output.focus_visual.is_some() {
            let focus_band = if let Some((_, band)) = z_guard {
                band
            } else {
                unbound_abi::LayerTier::classify(max_z)
            };
            let z_outer = focus_band.max();
            let z_inner = z_outer.saturating_sub(1);
            let focus_ctx = FocusAdornerContext {
                scroll_clip: self.active_scroll_clip(),
                active_clip_idx,
                active_transform_idx,
                active_transform: active_transform.map(|(_, affine)| affine),
                z_inner,
                z_outer,
                opacity: active_opacity,
            };
            self.focus_adorner_contexts.insert(span_key, focus_ctx);
            if output.focusable && !is_canvas {
                let fallback_rect = output
                    .hit
                    .as_ref()
                    .map(|h| h.bounds)
                    .or_else(|| output.a11y.as_ref().map(|a| a.bounds));
                if let Some(rect) = fallback_rect
                    && rect.size.x > 0.0
                    && rect.size.y > 0.0
                {
                    self.focusable_node_adorners
                        .insert(span_key, (rect, focus_ctx));
                }
            }

            if self.focus_visual_policy != FocusVisualPolicy::Never {
                if let Some(focus_spec) = output.focus_visual.filter(|_| !is_canvas) {
                    let mut adorner_prims = build_focus_adorner_primitives_in_context(
                        focus_spec,
                        focus_ctx,
                        self.outline_metrics,
                        self.corner_context,
                        self.viewport,
                    );
                    let opaque_surface = self.opaque_surface_depth > 0;
                    for prim in &mut adorner_prims {
                        apply_opaque_surface_flag_to(prim, opaque_surface);
                    }
                    let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                    self.primitives.extend(adorner_prims);
                    let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                    self.focus_adorner_spans.insert(span_key, (a_start, a_end));
                }
            }
        }
        if !output.inspector_params.is_empty() {
            let inspector_base = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
            if inspector_base != 0 {
                for payload in &mut output.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
                for overlay in &mut output.overlays {
                    for payload in &mut overlay.payloads {
                        if let Some(idx) = payload.image_extended_inspector_idx() {
                            *payload = payload
                                .with_extended_inspector_idx(idx.saturating_add(inspector_base));
                        }
                    }
                }
            }
            self.inspector_params.extend(output.inspector_params);
        }
        self.payloads.extend(output.payloads);
        if let Some(hit) = output.hit {
            self.regions.push(hit);
        }
        self.regions.extend(output.sub_hits);
        if let Some(node) = output.a11y {
            self.upsert_semantic(span_key, node);
        }
        for (sub_key, mut sub_node) in output.sub_a11y {
            if let Some((_, affine)) = active_transform {
                sub_node.bounds = affine.transform_rect_bounds(&sub_node.bounds);
            }
            if let Some(entry) = self.clip_stack.last().copied() {
                let clip_rect = entry.bounds;
                sub_node.bounds = sub_node.bounds.intersect(&clip_rect);
            }
            self.upsert_semantic(sub_key, sub_node);
            if span_key != sub_key
                && (span_key == self.semantics.root() || self.semantics.get(span_key).is_some())
            {
                self.semantics.reparent(sub_key, span_key);
            }
        }
        let root_emitted = output.focus_emits.iter().any(|emit| match emit {
            FocusEmit::BeginScope(scope) => scope.id == ScopeId::from_raw(span_key),
            FocusEmit::Node(node) => node.id == FocusId::new(span_key),
            FocusEmit::EndScope => false,
        });
        if let Some(fallback_node) = synthesize_fallback_focus_node(
            span_key,
            output.focusable,
            root_emitted,
            output.text_input_mode,
            output.focus_contract,
        ) {
            if span_key != 0 {
                self.hit_owners.push((span_key, owner_key));
            }
            self.focus_tree.push_node(fallback_node);
        }
        self.replay_focus_emits(Some(owner_key), output.focus_emits);
        let mut last_overlay_z = None;
        for overlay in output.overlays {
            let oz =
                self.push_overlay_surface(owner_key, overlay, active_transform, active_opacity);
            last_overlay_z = Some(oz);
        }
        for mut area in output.scroll_areas {
            if area.layer.is_above_flow() {
                if let Some(oz) = last_overlay_z {
                    area.z = oz.saturating_add(100);
                }
            } else {
                if let Some((_, affine)) = active_transform {
                    area.viewport = affine.transform_rect_bounds(&area.viewport);
                    if let Some(host) = area.scrollbar_host_rect {
                        area.scrollbar_host_rect = Some(affine.transform_rect_bounds(&host));
                    }
                }
                if area.clip_idx == CLIP_NONE {
                    if let Some((clip_idx, _)) = active_clip {
                        area.clip_idx = clip_idx;
                    }
                } else if let Some(clip_base) = local_clip_base {
                    area.clip_idx = area.clip_idx.saturating_add(clip_base);
                }
            }
            self.scroll_areas.push(area);
        }
    }

    pub fn set_viewport(&mut self, viewport: Rect) {
        self.viewport = Some(viewport);
    }

    #[must_use]
    pub const fn viewport(&self) -> Option<Rect> {
        self.viewport
    }

    pub fn set_overlay_z_floor(&mut self, z_floor: u16) {
        self.overlay_z_floor = z_floor;
    }

    #[must_use]
    pub fn allocated_overlay_z(&self, overlay_key: u64) -> Option<u16> {
        self.overlay_z_alloc.get(&overlay_key).copied()
    }

    fn allocate_overlay_z(
        &mut self,
        overlay_key: u64,
        kind: crate::overlay::OverlayKind,
        nested_level: u8,
        screen_bounds: Rect,
    ) -> u16 {
        use unbound_abi::LayerTier;
        if overlay_key != 0 {
            if let Some(&existing) = self.overlay_z_alloc.get(&overlay_key) {
                return existing;
            }
        }
        let z = match kind {
            crate::overlay::OverlayKind::FloatingChrome
            | crate::overlay::OverlayKind::WindowOverlay => {
                const STRIDE: u16 = LayerTier::GLOBAL_ISLAND_STRIDE;
                const SUBBAND_MAX: u16 = LayerTier::GLOBAL_ISLAND_MAX.saturating_sub(STRIDE - 1);
                let slot = self.next_window_overlay_slot;
                self.next_window_overlay_slot = self.next_window_overlay_slot.saturating_add(1);
                LayerTier::GLOBAL_ISLAND_BASE
                    .saturating_add(slot.saturating_mul(STRIDE))
                    .min(SUBBAND_MAX)
            }
            crate::overlay::OverlayKind::Menu | crate::overlay::OverlayKind::Popover
                if nested_level > 0 =>
            {
                let slot = self.next_popup_slot;
                self.next_popup_slot = self.next_popup_slot.saturating_add(1);
                let nested_offset =
                    u16::from(nested_level).saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE);
                LayerTier::TRANSIENT_POPUP_BASE
                    .saturating_add(nested_offset)
                    .saturating_add(slot.saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE))
                    .min(LayerTier::TRANSIENT_POPUP_MAX.saturating_sub(100))
                    .max(
                        self.overlay_z_floor
                            .saturating_add(LayerTier::TRANSIENT_POPUP_STRIDE),
                    )
            }
            crate::overlay::OverlayKind::Menu | crate::overlay::OverlayKind::Popover => {
                let slot = self.next_popup_slot;
                self.next_popup_slot = self.next_popup_slot.saturating_add(1);
                let band_z = LayerTier::TRANSIENT_POPUP_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE))
                    .min(LayerTier::TRANSIENT_POPUP_MAX.saturating_sub(100));
                if self.overlay_z_floor >= LayerTier::TRANSIENT_POPUP_BASE {
                    self.overlay_z_floor
                        .saturating_add(LayerTier::TRANSIENT_POPUP_STRIDE)
                        .saturating_add(slot.saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE))
                        .min(LayerTier::GLOBAL_NOTICE_BASE.saturating_sub(100))
                        .max(band_z)
                } else {
                    band_z
                }
            }
            crate::overlay::OverlayKind::Modal => {
                let slot = self.next_modal_slot;
                self.next_modal_slot = self.next_modal_slot.saturating_add(1);
                LayerTier::MODAL_STACK_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::MODAL_STACK_STRIDE))
                    .min(LayerTier::MODAL_STACK_MAX.saturating_sub(100))
                    .max(self.overlay_z_floor.saturating_add(100))
            }
            crate::overlay::OverlayKind::HoverPreview => LayerTier::GLOBAL_ISLAND_BASE,
            crate::overlay::OverlayKind::Tooltip => {
                let slot = self.next_topmost_slot;
                self.next_topmost_slot = self.next_topmost_slot.saturating_add(1);
                LayerTier::TOP_MOST_TOOLTIP_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::TOP_MOST_STRIDE))
                    .min(LayerTier::TOP_MOST_MAX)
            }
            crate::overlay::OverlayKind::Toast => {
                let mut reused_z = None;
                for (tier_z, rects) in &mut self.toast_tier_rects {
                    if !rects
                        .iter()
                        .any(|existing| existing.intersects(&screen_bounds))
                    {
                        rects.push(screen_bounds);
                        reused_z = Some(*tier_z);
                        break;
                    }
                }
                if let Some(tier_z) = reused_z {
                    tier_z
                } else {
                    let slot = self.next_topmost_slot;
                    self.next_topmost_slot = self.next_topmost_slot.saturating_add(1);
                    let notice_subband_max = LayerTier::GLOBAL_NOTICE_MAX
                        .saturating_sub(LayerTier::GLOBAL_NOTICE_STRIDE);
                    let tier_z = LayerTier::GLOBAL_NOTICE_BASE
                        .saturating_add(slot.saturating_mul(LayerTier::GLOBAL_NOTICE_STRIDE))
                        .min(notice_subband_max);
                    self.toast_tier_rects.push((tier_z, vec![screen_bounds]));
                    tier_z
                }
            }
        };
        if overlay_key != 0 {
            self.overlay_z_alloc.insert(overlay_key, z);
        }
        z
    }

    fn push_overlay_surface(
        &mut self,
        owner_key: u64,
        mut overlay: OverlaySurface,
        active_transform: Option<(u32, unbound_math::Affine2)>,
        active_opacity: f32,
    ) -> u16 {
        let delta = if let Some((_, affine)) = active_transform {
            let origin_box = Rect::new(overlay.bounds.origin.x, overlay.bounds.origin.y, 0.0, 0.0);
            let projected = affine.transform_rect_bounds(&origin_box).origin;
            Vec2::new(
                projected.x - overlay.bounds.origin.x,
                projected.y - overlay.bounds.origin.y,
            )
        } else {
            Vec2::ZERO
        };
        let has_delta = delta.x.abs() > 1e-4 || delta.y.abs() > 1e-4;
        if has_delta {
            overlay.bounds = overlay.bounds.translate(delta);
        }
        let slide_sample = overlay.slide_sample;
        let slide_offset = slide_sample.map_or(Vec2::ZERO, |s| s.offset);
        let visual_delta = delta + slide_offset;
        let has_visual_delta = visual_delta.x.abs() > 1e-4 || visual_delta.y.abs() > 1e-4;
        let visual_opacity = slide_sample.map_or(active_opacity, |s| {
            (active_opacity * s.opacity).clamp(0.0, 1.0)
        });
        let slide_clip_rect = slide_sample
            .and_then(|s| s.clip_rect)
            .map(|r| if has_delta { r.translate(delta) } else { r });
        let slide_clip_node = slide_clip_rect.map(|r| GpuClipNode::from_aabb(r.to_min_max_array()));

        let overlay_z = self.allocate_overlay_z(
            overlay.key,
            overlay.kind,
            overlay.nested_level,
            overlay.bounds,
        );
        let had_explicit_backdrop = overlay.backdrop.is_some();
        let concentric_outer = overlay
            .surface_chrome
            .as_ref()
            .map(|c| (c.rect, c.corner_radii));
        self.settle_primitives_with_concentric(
            &mut overlay.primitives,
            &overlay.concentric_prim_fallbacks,
            concentric_outer,
            true,
        );

        let mut overlay_chrome_meta: Option<(usize, Option<usize>, SurfaceRole, bool, f32)> = None;
        if let Some(mut chrome) = overlay.surface_chrome.take() {
            if chrome.node == 0 {
                chrome.node = overlay.key;
            }
            let resolved = chrome.resolve(self.surface_context);
            let mut audit_idx = None;
            if chrome.role == SurfaceRole::Overlay
                && chrome.rect.width() > 0.0
                && chrome.rect.height() > 0.0
                && let Some(bg) = resolved.primitives.iter().find(|p| {
                    p.prim_type() == unbound_gpu::PrimType::RoundedRect && p.fill_token_or_uv != 0
                })
            {
                let abs_bg_z = self.clamp_z_for_base(
                    overlay.key,
                    overlay_z,
                    overlay_z.saturating_add(bg.depth_u16()),
                );
                audit_idx = Some(self.overlay_surface_audits.len());
                self.overlay_surface_audits.push(OverlaySurfaceAuditRecord {
                    node: chrome.node,
                    rect: chrome.rect,
                    resolved_fill_opacity: bg.opacity(),
                    z: abs_bg_z,
                });
            }
            let resolved_prim_count = resolved.primitives.len();
            if !resolved.primitives.is_empty() {
                let mut merged = Vec::with_capacity(resolved_prim_count + overlay.primitives.len());
                merged.extend(resolved.primitives);
                merged.extend(overlay.primitives);
                overlay.primitives = merged;
            }
            if overlay.backdrop.is_none() && resolved.backdrop.is_some() {
                overlay.backdrop = resolved.backdrop;
                if resolved_prim_count > 0 {
                    let chrome_opacity = if chrome.opacity.is_finite() {
                        chrome.opacity.clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    overlay_chrome_meta = Some((
                        resolved_prim_count,
                        audit_idx,
                        chrome.role,
                        chrome.fill_override.is_some(),
                        chrome_opacity,
                    ));
                }
            }
        }

        let local_clip_base = if overlay.clips.is_empty() {
            None
        } else {
            let base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            for mut clip in overlay.clips {
                apply_corner_to_clip(&mut clip, self.corner_context);
                if has_visual_delta {
                    clip.aabb_clip[0] += visual_delta.x;
                    clip.aabb_clip[1] += visual_delta.y;
                    clip.aabb_clip[2] += visual_delta.x;
                    clip.aabb_clip[3] += visual_delta.y;
                    if is_finite_rounded_clip(clip.rounded_clip_0) {
                        clip.rounded_clip_0[0] += visual_delta.x;
                        clip.rounded_clip_0[1] += visual_delta.y;
                    }
                    if is_finite_rounded_clip(clip.rounded_clip_1) {
                        clip.rounded_clip_1[0] += visual_delta.x;
                        clip.rounded_clip_1[1] += visual_delta.y;
                    }
                }
                let final_clip = match slide_clip_node {
                    Some(ref sc) => intersect_clip_nodes(sc, &clip),
                    None => clip,
                };
                self.clips.push(final_clip);
            }
            Some(base)
        };
        let self_clip_idx = if overlay.clip_to_bounds
            && overlay.bounds.width() > 0.0
            && overlay.bounds.height() > 0.0
        {
            let moving_bounds = if slide_sample.is_some() {
                overlay.bounds.translate(slide_offset)
            } else {
                overlay.bounds
            };
            let clipped_bounds = match slide_clip_rect {
                Some(sc) => moving_bounds.intersect(&sc),
                None => moving_bounds,
            };
            let idx = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            self.clips.push(GpuClipNode::from_aabb([
                clipped_bounds.min().x,
                clipped_bounds.min().y,
                clipped_bounds.max().x,
                clipped_bounds.max().y,
            ]));
            Some(idx)
        } else if let Some(sc) = slide_clip_node {
            let idx = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            self.clips.push(sc);
            Some(idx)
        } else {
            None
        };

        let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        for primitive in &mut overlay.primitives {
            if has_visual_delta {
                primitive.local_pos[0] += visual_delta.x;
                primitive.local_pos[1] += visual_delta.y;
            }
            primitive.transform_idx = 0;
            if primitive.clip_idx == CLIP_NONE {
                if let Some(cidx) = self_clip_idx {
                    primitive.clip_idx = cidx;
                }
            } else if let Some(cbase) = local_clip_base {
                primitive.clip_idx = primitive.clip_idx.saturating_add(cbase);
            }
            let raw_abs_z = overlay_z.saturating_add(primitive.depth_u16());
            let abs_z = self.clamp_z_for_base(overlay.key, overlay_z, raw_abs_z);
            let scaled_opacity = if visual_opacity < 0.9999 {
                (primitive.opacity() * visual_opacity).clamp(0.0, 1.0)
            } else {
                primitive.opacity()
            };
            primitive.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(abs_z, scaled_opacity);
            if payload_base != 0 {
                primitive.extra_payload_idx =
                    primitive.extra_payload_idx.saturating_add(payload_base);
            }
        }
        let opaque_surface = self.opaque_surface_depth > 0;
        if opaque_surface {
            for primitive in &mut overlay.primitives {
                apply_opaque_surface_flag_to(primitive, true);
            }
        }
        let overlay_prim_start = self.primitives.len();
        self.primitives.extend(overlay.primitives);
        self.payloads.extend(overlay.payloads);
        if self.focus_visual_policy != FocusVisualPolicy::Never {
            if let Some(focus_spec) = overlay.focus_visual {
                let band = unbound_abi::LayerTier::classify(overlay_z);
                let slice_max = overlay_z
                    .saturating_add(band.stride().saturating_sub(1))
                    .min(band.max());
                let overlay_focus_ctx = FocusAdornerContext {
                    scroll_clip: self_clip_idx.map(|idx| (idx, overlay.bounds)),
                    active_clip_idx: self_clip_idx,
                    active_transform_idx: None,
                    active_transform: if has_visual_delta {
                        Some(unbound_math::Affine2::translation(visual_delta))
                    } else {
                        None
                    },
                    z_inner: slice_max.saturating_sub(1),
                    z_outer: slice_max,
                    opacity: visual_opacity,
                };
                let mut adorner_prims = build_focus_adorner_primitives_in_context(
                    focus_spec,
                    overlay_focus_ctx,
                    self.outline_metrics,
                    self.corner_context,
                    self.viewport,
                );
                if opaque_surface {
                    for prim in &mut adorner_prims {
                        apply_opaque_surface_flag_to(prim, true);
                    }
                }
                let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                self.primitives.extend(adorner_prims);
                let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                if overlay.key != 0 {
                    self.focus_adorner_contexts
                        .insert(overlay.key, overlay_focus_ctx);
                    self.focus_adorner_spans
                        .insert(overlay.key, (a_start, a_end));
                } else if !self.focus_adorner_spans.contains_key(&owner_key) {
                    self.focus_adorner_contexts
                        .insert(owner_key, overlay_focus_ctx);
                    self.focus_adorner_spans.insert(owner_key, (a_start, a_end));
                }
            }
        }

        for mut hit in overlay.hits {
            apply_corner_to_hit(&mut hit, self.corner_context);
            if has_delta {
                hit.bounds = hit.bounds.translate(delta);
                if let Some(clip) = hit.clip.as_mut() {
                    clip.rect = clip.rect.translate(delta);
                }
            }
            if overlay.clip_to_bounds
                && overlay.bounds.width() > 0.0
                && overlay.bounds.height() > 0.0
            {
                hit.bounds = hit.bounds.intersect(&overlay.bounds);
                hit.clip = Some(match hit.clip.take() {
                    Some(existing) => ClipRect {
                        rect: existing.rect.intersect(&overlay.bounds),
                        radii: existing.radii,
                        corner_n: existing.corner_n,
                    },
                    None => ClipRect::new(overlay.bounds),
                });
            }
            hit.layer = unbound_input::HitLayer::from_z(overlay_z);
            let raw_hit_z = u32::from(overlay_z).saturating_add(hit.z);
            hit.z = self.clamp_hit_z_for_base(hit.node, overlay_z, raw_hit_z);
            self.hit_owners.push((hit.node, owner_key));
            if overlay.key != 0 {
                self.overlay_hit_owners.push((hit.node, overlay.key));
            }
            self.regions.push(hit);
        }

        if let Some(mut backdrop) = overlay.backdrop {
            if had_explicit_backdrop {
                apply_corner_to_backdrop(&mut backdrop, self.corner_context);
            }
            if has_visual_delta {
                backdrop.rect = backdrop.rect.translate(visual_delta);
            }
            if overlay.clip_to_bounds
                && overlay.bounds.width() > 0.0
                && overlay.bounds.height() > 0.0
            {
                let moving_bounds = if slide_sample.is_some() {
                    overlay.bounds.translate(slide_offset)
                } else {
                    overlay.bounds
                };
                backdrop.rect = backdrop.rect.intersect(&moving_bounds);
            }
            if let Some(sc) = slide_clip_rect {
                backdrop.rect = backdrop.rect.intersect(&sc);
            }
            if !backdrop.rect.is_empty() {
                if visual_opacity < 0.9999 {
                    backdrop.opacity = (backdrop.opacity * visual_opacity).clamp(0.0, 1.0);
                }
                backdrop.z = self.clamp_z_for_base(overlay.key, overlay_z, overlay_z);
                let bd_idx = self.backdrops.len();
                self.backdrops.push(backdrop);
                if let Some((prim_count, audit_idx, role, has_fill_override, chrome_opacity)) =
                    overlay_chrome_meta
                {
                    let effective_opacity = if visual_opacity < 0.9999 {
                        (chrome_opacity * visual_opacity).clamp(0.0, 1.0)
                    } else {
                        chrome_opacity
                    };
                    self.backdrop_surface_bindings.push(BackdropSurfaceBinding {
                        base_primitive_idx: overlay_prim_start,
                        highlight_primitive_idx: (prim_count > 1).then_some(overlay_prim_start + 1),
                        audit_idx,
                        is_canvas: false,
                        role,
                        has_fill_override,
                        chrome_opacity,
                        effective_opacity,
                        backdrop_idx: bd_idx,
                    });
                }
            }
        }

        for (sub_key, mut sub_node) in overlay.a11y {
            if has_delta {
                sub_node.bounds = sub_node.bounds.translate(delta);
            }
            self.upsert_semantic(sub_key, sub_node);
            if owner_key != sub_key
                && (owner_key == self.semantics.root() || self.semantics.get(owner_key).is_some())
            {
                self.semantics.reparent(sub_key, owner_key);
            }
        }
        let has_explicit_overlay_scope = overlay.key != 0
            && overlay.focus_emits.iter().any(|emit| {
                matches!(
                    emit,
                    FocusEmit::BeginScope(scope) if scope.id == ScopeId::from_raw(overlay.key)
                )
            });
        let wrap_overlay_scope = overlay.key != 0
            && !has_explicit_overlay_scope
            && (!overlay.focus_emits.is_empty()
                || overlay.kind == crate::overlay::OverlayKind::Modal);
        if wrap_overlay_scope {
            self.hit_owners.push((overlay.key, owner_key));
            let mut scope = FocusScope::new(ScopeId::from_raw(overlay.key));
            if overlay.kind == crate::overlay::OverlayKind::Modal {
                scope = scope.with_navigation(TabNavigationMode::Cycle);
            }
            self.focus_tree.begin_scope(scope);
        }
        self.replay_focus_emits(Some(owner_key), overlay.focus_emits);
        if wrap_overlay_scope {
            self.focus_tree.end_scope();
        }
        overlay_z
    }

    pub fn push_hit(&mut self, mut hit: HitRegion) {
        if self.in_redaction_scope() {
            return;
        }
        apply_corner_to_hit(&mut hit, self.corner_context);
        if let Some((z_base, band)) = self.active_z_guard {
            hit.z = self.clamp_hit_z_for_guard(hit.node, z_base, band, hit.z);
        }
        self.scope_hit(&mut hit);
        self.regions.push(hit);
    }

    fn scope_hit(&self, hit: &mut HitRegion) {
        if let Some(affine) = self
            .transform_stack
            .last()
            .and_then(|entry| entry.hit_affine)
        {
            hit.bounds = affine.transform_rect_bounds(&hit.bounds);
            if let Some(clip) = hit.clip.as_mut() {
                clip.rect = affine.transform_rect_bounds(&clip.rect);
            }
        }
        if let Some(clip_rect) = self.clip_stack.last().and_then(|entry| entry.hit_bounds) {
            hit.bounds = hit.bounds.intersect(&clip_rect);
            hit.clip = Some(match hit.clip.take() {
                Some(existing) => ClipRect {
                    rect: existing.rect.intersect(&clip_rect),
                    radii: existing.radii,
                    corner_n: existing.corner_n,
                },
                None => ClipRect::new(clip_rect),
            });
        }
    }

    #[must_use]
    pub fn span(&self, key: u64) -> Option<&[GpuPrimitiveInstance]> {
        let (start, end) = *self.node_spans.get(&key)?;
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        self.primitives.get(start..end)
    }

    #[must_use]
    pub fn focus_adorner_span(&self, key: u64) -> Option<&[GpuPrimitiveInstance]> {
        let (start, end) = *self.focus_adorner_spans.get(&key)?;
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        self.primitives.get(start..end)
    }

    pub fn update_owner_primitives(&mut self, key: u64, mut output: WidgetOutput) -> bool {
        let Some(&(start, end)) = self.node_spans.get(&key) else {
            return false;
        };
        let (Ok(start_idx), Ok(end_idx)) = (usize::try_from(start), usize::try_from(end)) else {
            return false;
        };
        let expected_len = end_idx.saturating_sub(start_idx);
        if output.primitives.len() != expected_len || end_idx > self.primitives.len() {
            return false;
        }
        let ctx = self
            .focus_adorner_contexts
            .get(&key)
            .copied()
            .unwrap_or(FocusAdornerContext {
                scroll_clip: None,
                active_clip_idx: None,
                active_transform_idx: None,
                active_transform: None,
                z_inner: unbound_abi::LayerTier::FLOW_MAX.saturating_sub(1),
                z_outer: unbound_abi::LayerTier::FLOW_MAX,
                opacity: 1.0,
            });

        let apply_corner = !is_identity_corner_context(self.corner_context);
        let concentric_outer = output.concentric_outer;
        self.settle_primitives_with_concentric(
            &mut output.primitives,
            &output.concentric_prim_fallbacks,
            concentric_outer,
            apply_corner,
        );
        self.apply_outset_outlines(&mut output, self.corner_context);
        if ctx.opacity < 0.9999 {
            for primitive in &mut output.primitives {
                let scaled = (primitive.opacity() * ctx.opacity).clamp(0.0, 1.0);
                primitive.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), scaled);
            }
        }
        if let Some(transform_idx) = ctx.active_transform_idx {
            for primitive in &mut output.primitives {
                if primitive.transform_idx == 0 {
                    primitive.transform_idx = transform_idx;
                }
            }
        }
        if let Some(clip_idx) = ctx.active_clip_idx {
            for primitive in &mut output.primitives {
                if primitive.clip_idx == CLIP_NONE {
                    primitive.clip_idx = clip_idx;
                }
            }
        }

        self.primitives[start_idx..end_idx].copy_from_slice(&output.primitives);

        let effective_focus_visual = if self.focus_visual_policy == FocusVisualPolicy::Never {
            None
        } else {
            output.focus_visual
        };
        match effective_focus_visual {
            Some(spec) => {
                let adorner_prims = build_focus_adorner_primitives_in_context(
                    spec,
                    ctx,
                    self.outline_metrics,
                    self.corner_context,
                    self.viewport,
                );
                if let Some(&(a_start, a_end)) = self.focus_adorner_spans.get(&key) {
                    if let (Ok(as_idx), Ok(ae_idx)) =
                        (usize::try_from(a_start), usize::try_from(a_end))
                    {
                        if ae_idx.saturating_sub(as_idx) == adorner_prims.len()
                            && ae_idx <= self.primitives.len()
                        {
                            self.primitives[as_idx..ae_idx].copy_from_slice(&adorner_prims);
                            return true;
                        }
                    }
                }
                let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                self.primitives.extend(adorner_prims);
                let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                self.focus_adorner_spans.insert(key, (a_start, a_end));
            }
            None => {
                if let Some(&(a_start, a_end)) = self.focus_adorner_spans.get(&key) {
                    if let (Ok(as_idx), Ok(ae_idx)) =
                        (usize::try_from(a_start), usize::try_from(a_end))
                    {
                        if ae_idx <= self.primitives.len() {
                            for prim in &mut self.primitives[as_idx..ae_idx] {
                                prim.z_and_opacity =
                                    GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), 0.0);
                            }
                        }
                    }
                }
            }
        }
        true
    }
}

pub struct WidgetHarness<D: WidgetDesc> {
    pub app: TestApp,
    pub desc: D,
    pub glyphs: Vec<GlyphQuad>,
    pub output: WidgetOutput,
    baked: ControlState,
}

impl<D: WidgetDesc> WidgetHarness<D> {
    #[must_use]
    pub fn new(desc: D, glyphs: Vec<GlyphQuad>) -> Self {
        Self::with_viewport(desc, glyphs, DEFAULT_VIEWPORT)
    }

    #[must_use]
    pub fn with_viewport(desc: D, glyphs: Vec<GlyphQuad>, viewport: (f32, f32)) -> Self {
        let mut harness = Self {
            app: TestApp::new(viewport),
            desc,
            glyphs,
            output: WidgetOutput::default(),
            baked: ControlState::default(),
        };
        harness.rebuild();
        harness
    }

    #[must_use]
    pub fn node_key(&self) -> u64 {
        self.desc.key()
    }

    #[must_use]
    pub fn state(&self) -> ControlState {
        ControlState::resolve(
            self.desc.key(),
            &self.app.router,
            self.app.focused_key(),
            self.desc.disabled(),
            self.desc.selected(),
        )
    }

    pub fn rebuild(&mut self) {
        let state = self.state();
        self.output = self.desc.emit(state, &mut self.glyphs);
        self.install();
        self.baked = state;
    }

    pub fn sync(&mut self) -> bool {
        let state = self.state();
        if state == self.baked {
            return false;
        }
        self.rebuild();
        true
    }

    fn install(&mut self) {
        let key = self.desc.key();
        let mut semantics = Semantics::new(key);
        if let Some(node) = self.output.a11y.clone() {
            semantics.upsert(key, node);
        }
        let regions = self.output.hit.clone().into_iter().collect();
        self.app.install(regions, semantics);
    }

    #[must_use]
    pub fn screen_center(&self) -> Vec2 {
        self.app.canvas_to_screen(self.desc.rect().center())
    }

    pub fn hover(&mut self) {
        self.hover_at(self.screen_center());
    }

    pub fn hover_at(&mut self, screen: Vec2) {
        self.app.move_to(screen);
        self.sync();
    }

    pub fn press(&mut self) {
        self.app.pointer_down();
        self.sync();
    }

    pub fn release(&mut self) -> Vec<PointerEvent> {
        let events = self.app.pointer_up();
        self.sync();
        events
    }

    pub fn click(&mut self) -> ClickReport {
        let report = self.app.click(self.screen_center());
        self.sync();
        report
    }

    pub fn focus(&mut self) {
        self.app.set_focus_key(self.desc.key());
        self.sync();
    }

    pub fn blur(&mut self) {
        self.app.clear_focus();
        self.sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CornerPreset, CornerRadiusScale, CornerSettings, FeatureCardDesc, FluentIcon,
        HdrInspectorParams, ImageDesc, ItemsViewDesc, SwitchDesc, SwitchTokens,
        concentric_outset_radius, emit_feature_card, emit_image, emit_items_view,
        resolve_concentric_outset_radii,
    };
    use unbound_input::Router;

    #[test]
    fn the_collector_records_a_span_per_widget() {
        let mut collector = SceneCollector::new(1);
        let first = WidgetOutput {
            primitives: vec![GpuPrimitiveInstance::default(); 3],
            ..WidgetOutput::default()
        };
        let second = WidgetOutput {
            primitives: vec![GpuPrimitiveInstance::default(); 2],
            ..WidgetOutput::default()
        };
        collector.push(10, first);
        collector.push(20, second);

        assert_eq!(collector.node_spans.get(&10), Some(&(0, 3)));
        assert_eq!(collector.node_spans.get(&20), Some(&(3, 5)));
        assert_eq!(
            collector.span(20).map(<[GpuPrimitiveInstance]>::len),
            Some(2)
        );
        assert_eq!(collector.span(30), None);
    }

    #[test]
    fn a_focusable_widget_joins_the_tab_order() {
        let mut collector = SceneCollector::new(1);
        let output = WidgetOutput {
            focusable: true,
            ..WidgetOutput::default()
        };
        collector.push(10, output);
        assert!(collector.focus_tree().is_focusable(FocusId::new(10)));
        assert_eq!(collector.focus_tree().node_count(), 1);
    }

    fn rounded_clip(rect: Rect, radius: f32) -> GpuClipNode {
        let mut node = GpuClipNode::from_aabb(rect.to_min_max_array());
        node.rounded_clip_0 = rect.to_center_half();
        node.radii_0 = [f32_to_f16(radius); 4];
        node
    }

    #[test]
    fn a_third_nested_rounded_clip_is_folded_not_dropped() {
        let mut collector = SceneCollector::new(1);
        let outer = Rect::new(0.0, 0.0, 200.0, 200.0);
        let middle = Rect::new(10.0, 10.0, 180.0, 180.0);
        let inner = Rect::new(20.0, 20.0, 160.0, 160.0);

        collector.push_clip(rounded_clip(outer, 40.0), outer);
        collector.push_clip(rounded_clip(middle, 16.0), middle);
        let index = collector.push_clip(rounded_clip(inner, 8.0), inner);

        let node = collector.clips[index as usize];
        assert_eq!(node.rounded_clip_0, inner.to_center_half());
        assert_eq!(node.rounded_clip_1, middle.to_center_half());
        let folded = f16_to_f32(node.radii_1[0]);
        assert!(
            (folded - 30.0).abs() < 0.05,
            "outer arc must raise the kept radius: {folded}"
        );
        assert!(
            folded < 40.0,
            "the folded radius never exceeds the outer one"
        );
    }

    #[test]
    fn payload_indices_are_rebased_for_every_widget() {
        let widget = |indices: &[u32]| WidgetOutput {
            primitives: indices
                .iter()
                .map(|&index| GpuPrimitiveInstance {
                    extra_payload_idx: index,
                    ..Default::default()
                })
                .collect(),
            payloads: indices.iter().map(|_| GpuPayload::default()).collect(),
            ..Default::default()
        };

        let mut collector = SceneCollector::new(0);
        collector.push(1, widget(&[0, 1]));
        collector.push(2, widget(&[0, 1, 2]));

        assert_eq!(collector.payloads.len(), 5);
        let indices: Vec<u32> = collector
            .primitives
            .iter()
            .map(|p| p.extra_payload_idx)
            .collect();
        assert_eq!(indices, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn appended_scenes_are_rebased_after_existing_primitives() {
        let mut collector = SceneCollector::new(0);
        collector.push(
            1,
            WidgetOutput {
                primitives: vec![GpuPrimitiveInstance::default()],
                payloads: vec![GpuPayload::default()],
                ..Default::default()
            },
        );
        collector.push_transform(GpuTransform::IDENTITY);
        collector.push_clip(GpuClipNode::default(), Rect::ZERO);

        let scene = [
            GpuPrimitiveInstance {
                extra_payload_idx: 3,
                transform_idx: 1,
                clip_idx: 2,
                ..Default::default()
            },
            GpuPrimitiveInstance {
                extra_payload_idx: 0,
                transform_idx: TRANSFORM_ANIMATED_BIT | 1,
                clip_idx: CLIP_NONE,
                ..Default::default()
            },
        ];
        collector.append_scene(
            &scene,
            &[GpuTransform::IDENTITY],
            &[GpuClipNode::default()],
            &[GpuPayload::default()],
        );

        let rebased = collector.primitives[1];
        assert_eq!(rebased.extra_payload_idx, 4);
        assert_eq!(rebased.transform_idx, 3);
        assert_eq!(rebased.clip_idx, 3);
        let animated = collector.primitives[2];
        assert_eq!(animated.extra_payload_idx, 1);
        assert_eq!(animated.transform_idx, TRANSFORM_ANIMATED_BIT | 3);
        assert_eq!(animated.clip_idx, CLIP_NONE);
    }

    #[test]
    fn widget_output_extend_relocates_local_clips_and_preserves_clip_none() {
        let mut first = WidgetOutput::default();
        let c0 = first.push_clip(GpuClipNode::from_aabb([0.0, 0.0, 100.0, 100.0]));
        assert_eq!(c0, 0);
        first.primitives.push(GpuPrimitiveInstance {
            clip_idx: c0,
            ..Default::default()
        });

        let mut second = WidgetOutput::default();
        let s0 = second.push_clip(GpuClipNode::from_aabb([10.0, 10.0, 80.0, 80.0]));
        let s1 = second.push_clip(GpuClipNode::from_aabb([20.0, 20.0, 60.0, 60.0]));
        assert_eq!(s0, 0);
        assert_eq!(s1, 1);
        second.primitives.push(GpuPrimitiveInstance {
            clip_idx: s0,
            ..Default::default()
        });
        second.primitives.push(GpuPrimitiveInstance {
            clip_idx: CLIP_NONE,
            ..Default::default()
        });
        second.primitives.push(GpuPrimitiveInstance {
            clip_idx: s1,
            ..Default::default()
        });

        first.extend(second);

        assert_eq!(first.clips.len(), 3);
        assert_eq!(first.primitives[0].clip_idx, 0);
        assert_eq!(first.primitives[1].clip_idx, 1);
        assert_eq!(first.primitives[2].clip_idx, CLIP_NONE);
        assert_eq!(first.primitives[3].clip_idx, 2);
    }

    #[test]
    fn intersect_clip_nodes_handles_aabb_single_rounded_and_full_slots() {
        let outer_aabb = GpuClipNode::from_aabb([0.0, 10.0, 200.0, 300.0]);
        let inner_aabb = GpuClipNode::from_aabb([50.0, 0.0, 150.0, 250.0]);
        let merged_aabb = intersect_clip_nodes(&outer_aabb, &inner_aabb);
        assert_eq!(merged_aabb.aabb_clip, [50.0, 10.0, 150.0, 250.0]);
        assert_eq!(merged_aabb.radii_0, [0; 4]);
        assert_eq!(merged_aabb.radii_1, [0; 4]);

        let outer_r = Rect::new(0.0, 0.0, 200.0, 200.0);
        let outer_rounded = rounded_clip(outer_r, 12.0);
        let inner_rect = GpuClipNode::from_aabb([20.0, 30.0, 180.0, 190.0]);
        let merged_single = intersect_clip_nodes(&outer_rounded, &inner_rect);
        assert_eq!(merged_single.aabb_clip, [20.0, 30.0, 180.0, 190.0]);
        assert_eq!(merged_single.rounded_clip_0, outer_rounded.rounded_clip_0);
        assert_eq!(merged_single.radii_0, outer_rounded.radii_0);
        assert_eq!(merged_single.radii_1, [0; 4]);

        let outer_r1 = Rect::new(10.0, 10.0, 180.0, 180.0);
        let mut outer_full = rounded_clip(outer_r, 16.0);
        outer_full.rounded_clip_1 = outer_r1.to_center_half();
        outer_full.radii_1 = [f32_to_f16(8.0); 4];
        let inner_r = Rect::new(20.0, 25.0, 120.0, 100.0);
        let inner_rounded = rounded_clip(inner_r, 6.0);
        let merged_full = intersect_clip_nodes(&outer_full, &inner_rounded);
        assert_eq!(merged_full.aabb_clip, [20.0, 25.0, 140.0, 125.0]);
        assert_eq!(merged_full.rounded_clip_0, outer_full.rounded_clip_0);
        assert_eq!(merged_full.radii_0, outer_full.radii_0);
        assert_eq!(merged_full.rounded_clip_1, outer_full.rounded_clip_1);
        assert_eq!(merged_full.radii_1, outer_full.radii_1);
    }

    #[test]
    fn scene_collector_transforms_push_clip_and_local_clips_under_scroll_transform() {
        let mut collector = SceneCollector::new(1);
        let viewport = Rect::new(0.0, 100.0, 800.0, 600.0);
        let vp_clip = GpuClipNode::from_aabb([0.0, 100.0, 800.0, 700.0]);
        collector.push_clip(vp_clip, viewport);

        let mut scroll_tf = GpuTransform::IDENTITY;
        scroll_tf.translation = [0.0, -2000.0];
        collector.push_transform(scroll_tf);

        let child_world = Rect::new(20.0, 2150.0, 200.0, 200.0);
        let child_clip = rounded_clip(child_world, 8.0);
        let pushed_idx = collector.push_clip(child_clip, child_world);
        let pushed = collector.clips[pushed_idx as usize];
        assert_eq!(pushed.aabb_clip, [20.0, 150.0, 220.0, 350.0]);
        assert!((pushed.rounded_clip_0[1] - 250.0).abs() < 1e-3);
        collector.pop_clip();

        let mut out = WidgetOutput::default();
        let local_idx = out.push_clip(GpuClipNode::from_aabb([10.0, 2600.0, 300.0, 2800.0]));
        let prim = GpuPrimitiveInstance {
            clip_idx: local_idx,
            ..Default::default()
        };
        out.primitives.push(prim);
        collector.push(99, out);

        let prim_clip_idx = collector.primitives[0].clip_idx as usize;
        assert_eq!(
            collector.clips[prim_clip_idx].aabb_clip,
            [10.0, 600.0, 300.0, 700.0]
        );

        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn scene_collector_push_intersects_and_relocates_local_clips() {
        let mut collector = SceneCollector::new(0);
        let outer_rect = Rect::new(10.0, 10.0, 200.0, 200.0);
        let outer_idx = collector.push_clip(rounded_clip(outer_rect, 8.0), outer_rect);
        assert_eq!(outer_idx, 0);

        let mut out = WidgetOutput::default();
        let local_idx = out.push_clip(GpuClipNode::from_aabb([0.0, 40.0, 180.0, 160.0]));
        out.primitives.push(GpuPrimitiveInstance {
            clip_idx: local_idx,
            ..Default::default()
        });
        out.primitives.push(GpuPrimitiveInstance {
            clip_idx: CLIP_NONE,
            ..Default::default()
        });

        collector.push(42, out);

        assert_eq!(collector.clips.len(), 2);
        assert_eq!(collector.primitives[0].clip_idx, 1);
        assert_eq!(collector.clips[1].aabb_clip, [10.0, 40.0, 180.0, 160.0]);
        assert_eq!(collector.clips[1].radii_0, collector.clips[0].radii_0);
        assert_eq!(collector.primitives[1].clip_idx, outer_idx);
    }

    #[test]
    fn scene_collector_push_with_owner_preserves_span_key_and_maps_hit_owners() {
        let mut collector = SceneCollector::new(0);
        let owner_key = 0x7000;
        let span_key = 0x7001;
        let sub_key = 0x7002;
        let rect = Rect::new(10.0, 10.0, 100.0, 28.0);
        let mut out = WidgetOutput {
            primitives: vec![GpuPrimitiveInstance::default()],
            hit: Some(HitRegion::ui(span_key, 1, rect)),
            ..Default::default()
        };
        out.sub_hits.push(HitRegion::ui(sub_key, 2, rect));

        collector.push_with_owner(span_key, owner_key, out);

        assert_eq!(collector.node_spans.get(&span_key), Some(&(0, 1)));
        assert!(!collector.node_spans.contains_key(&owner_key));
        assert!(collector.hit_owners.contains(&(span_key, owner_key)));
        assert!(collector.hit_owners.contains(&(sub_key, owner_key)));
    }

    #[test]
    fn overlay_surface_append_child_output_relocates_indices_and_promotes_metadata() {
        let bounds = Rect::new(0.0, 0.0, 320.0, 240.0);
        let mut surface = OverlaySurface::popover(0x100, bounds);
        surface.payloads.push(GpuPayload::default());
        surface.payloads.push(GpuPayload::default());
        surface
            .clips
            .push(GpuClipNode::from_aabb([0.0, 0.0, 320.0, 240.0]));

        let child_key = 0x200;
        let sub_hit_key = 0x201;
        let sub_a11y_key = 0x202;
        let sub_focus_key = 0x203;
        let child_rect = Rect::new(10.0, 12.0, 120.0, 28.0);
        let sub_rect = Rect::new(110.0, 14.0, 20.0, 20.0);

        let mut child = WidgetOutput::default();
        let local_clip = child.push_clip(GpuClipNode::from_aabb([10.0, 12.0, 130.0, 40.0]));
        assert_eq!(local_clip, 0);
        child.payloads.push(GpuPayload::default());
        let glyph_prim = GpuPrimitiveInstance {
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                unbound_gpu::data::PrimType::Glyph,
                unbound_gpu::data::BlendMode::Normal,
                0,
            ),
            extra_payload_idx: 0,
            clip_idx: local_clip,
            ..Default::default()
        };
        child.primitives.push(glyph_prim);

        let unclipped_prim = GpuPrimitiveInstance {
            clip_idx: CLIP_NONE,
            ..Default::default()
        };
        child.primitives.push(unclipped_prim);

        child.hit = Some(HitRegion::ui(child_key, 2, child_rect));
        child.sub_hits.push(HitRegion::ui(sub_hit_key, 3, sub_rect));
        child.a11y = Some(A11yNode::new(
            accesskit::Role::TextInput,
            "Search",
            child_rect,
        ));
        child.sub_a11y.push((
            sub_a11y_key,
            A11yNode::new(accesskit::Role::Button, "Clear", sub_rect),
        ));
        child.focusable = true;
        child.push_focus_node(FocusNode::new(FocusId::new(sub_focus_key)));

        surface.append_child_output(child_key, child);

        assert_eq!(surface.primitives.len(), 2);
        assert_eq!(surface.payloads.len(), 3);
        assert_eq!(surface.clips.len(), 2);
        assert_eq!(surface.primitives[0].extra_payload_idx, 2);
        assert_eq!(surface.primitives[0].clip_idx, 1);
        assert_eq!(surface.primitives[1].clip_idx, CLIP_NONE);

        assert_eq!(surface.hits.len(), 2);
        assert_eq!(surface.hits[0].node, child_key);
        assert_eq!(surface.hits[1].node, sub_hit_key);

        assert_eq!(surface.a11y.len(), 2);
        assert_eq!(surface.a11y[0].0, child_key);
        assert_eq!(surface.a11y[1].0, sub_a11y_key);

        assert_eq!(
            surface.focus_emits.as_slice(),
            &[
                FocusEmit::Node(FocusNode::new(FocusId::new(child_key))),
                FocusEmit::Node(FocusNode::new(FocusId::new(sub_focus_key))),
            ]
        );
    }

    #[test]
    fn overlay_surface_append_child_output_skips_unfocusable_root_but_keeps_sub_focus() {
        let mut surface = OverlaySurface::popover(0x300, Rect::new(0.0, 0.0, 200.0, 120.0));
        let mut child = WidgetOutput {
            focusable: false,
            ..Default::default()
        };
        child.push_focus_node(FocusNode::new(FocusId::new(0x302)));

        surface.append_child_output(0x301, child);

        assert_eq!(
            surface.focus_emits.as_slice(),
            &[FocusEmit::Node(FocusNode::new(FocusId::new(0x302)))]
        );
    }

    #[test]
    fn scene_collector_rebases_extended_inspector_indices_across_outputs() {
        let mut collector = SceneCollector::new(1);
        let hdr_a = HdrInspectorParams {
            exposure_ev: 1.0,
            source_srgb: false,
            ..HdrInspectorParams::default()
        };
        let hdr_b = HdrInspectorParams {
            exposure_ev: -1.5,
            source_srgb: true,
            ..HdrInspectorParams::default()
        };
        let desc_a = ImageDesc::new(Rect::new(0.0, 0.0, 64.0, 64.0), Vec2::new(64.0, 64.0), 1)
            .with_hdr_inspector(hdr_a);
        let desc_b = ImageDesc::new(Rect::new(80.0, 0.0, 64.0, 64.0), Vec2::new(64.0, 64.0), 2)
            .with_hdr_inspector(hdr_b);

        collector.push(10, emit_image(10, &desc_a, ControlState::default()));
        collector.push(11, emit_image(11, &desc_b, ControlState::default()));

        assert_eq!(collector.inspector_params.len(), 2);
        assert_eq!(collector.inspector_params[0], hdr_a.to_gpu_params());
        assert_eq!(collector.inspector_params[1], hdr_b.to_gpu_params());
        assert_eq!(
            collector.payloads[0].image_extended_inspector_idx(),
            Some(0)
        );
        assert_eq!(
            collector.payloads[1].image_extended_inspector_idx(),
            Some(1)
        );

        collector.reset(1);
        assert!(collector.inspector_params.is_empty());
    }

    #[test]
    fn widget_output_extend_and_append_child_rebase_inspector_params() {
        let hdr_a = HdrInspectorParams {
            exposure_ev: 0.75,
            source_srgb: false,
            ..HdrInspectorParams::default()
        };
        let hdr_b = HdrInspectorParams {
            exposure_ev: -1.25,
            source_srgb: true,
            ..HdrInspectorParams::default()
        };
        let hdr_c = HdrInspectorParams {
            exposure_ev: 2.0,
            source_srgb: false,
            ..HdrInspectorParams::default()
        };

        let desc_a = ImageDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0), Vec2::new(32.0, 32.0), 1)
            .with_hdr_inspector(hdr_a);
        let desc_b = ImageDesc::new(Rect::new(40.0, 0.0, 32.0, 32.0), Vec2::new(32.0, 32.0), 2)
            .with_hdr_inspector(hdr_b);
        let desc_c = ImageDesc::new(Rect::new(80.0, 0.0, 32.0, 32.0), Vec2::new(32.0, 32.0), 3)
            .with_hdr_inspector(hdr_c);

        let mut base = emit_image(20, &desc_a, ControlState::default());
        let mut ext = emit_image(21, &desc_b, ControlState::default());
        let mut overlay = OverlaySurface::popover(22, Rect::new(0.0, 0.0, 64.0, 64.0));
        overlay.payloads.push(
            GpuPayload::image_with_channel(
                [0.0, 0.0],
                [1.0, 1.0],
                unbound_gpu::data::ImageChannelMask::Rgba,
                true,
            )
            .with_extended_inspector_idx(0),
        );
        ext.overlays.push(overlay);

        base.extend(ext);
        assert_eq!(base.inspector_params.len(), 2);
        assert_eq!(base.inspector_params[0], hdr_a.to_gpu_params());
        assert_eq!(base.inspector_params[1], hdr_b.to_gpu_params());
        assert_eq!(base.payloads[0].image_extended_inspector_idx(), Some(0));
        assert_eq!(base.payloads[1].image_extended_inspector_idx(), Some(1));
        assert_eq!(
            base.overlays[0].payloads[0].image_extended_inspector_idx(),
            Some(1)
        );

        let child = emit_image(23, &desc_c, ControlState::default());
        base.append_child_primitives(child);
        assert_eq!(base.inspector_params.len(), 3);
        assert_eq!(base.inspector_params[2], hdr_c.to_gpu_params());
        assert_eq!(base.payloads[2].image_extended_inspector_idx(), Some(2));
    }

    #[test]
    fn focus_adorner_emits_dual_layer_and_escapes_layout_clip() {
        let mut collector = SceneCollector::new(1);
        let layout_rect = Rect::new(10.0, 10.0, 100.0, 40.0);
        let layout_clip_idx = collector.push_clip(
            GpuClipNode::from_aabb(layout_rect.to_min_max_array()),
            layout_rect,
        );

        let ctrl_rect = Rect::new(20.0, 14.0, 88.0, 32.0);
        let mut out =
            WidgetOutput::default().with_focus_visual(FocusVisualSpec::standard(ctrl_rect, 4.0));
        out.primitives
            .push(primitive::surface(ctrl_rect, 4.0, Token::CONTROL_FILL, 10));
        collector.push(100, out);
        collector.pop_clip();

        let body = collector.span(100).expect("body span must exist");
        assert_eq!(body.len(), 1);
        assert_eq!(body[0].clip_idx, layout_clip_idx);

        let adorner = collector
            .focus_adorner_span(100)
            .expect("focus adorner span must exist");
        assert_eq!(adorner.len(), 2);
        let inner = adorner[0];
        let outer = adorner[1];

        assert_eq!(inner.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(outer.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(inner.clip_idx, CLIP_NONE);
        assert_eq!(outer.clip_idx, CLIP_NONE);
        assert_eq!(
            inner.border_token_or_tex as u16,
            Token::FOCUS_RING_INNER.raw()
        );
        assert_eq!(outer.border_token_or_tex as u16, Token::FOCUS_RING.raw());
        assert!((unbound_math::f16_to_f32(inner.border_width) - 0.5).abs() < 1e-4);
        assert!((unbound_math::f16_to_f32(outer.border_width) - 1.0).abs() < 1e-4);
        assert!((inner.opacity() - 1.0).abs() < 1e-3);
        assert!((outer.opacity() - 1.0).abs() < 1e-3);

        assert_eq!(outer.local_pos, [18.5, 12.5]);
        assert_eq!(outer.size, [91.0, 35.0]);
        assert_eq!(inner.local_pos, [19.5, 13.5]);
        assert_eq!(inner.size, [89.0, 33.0]);

        assert!((unbound_math::f16_to_f32(inner.corner_radii[0]) - 4.5).abs() < 0.05);
        assert!((unbound_math::f16_to_f32(outer.corner_radii[0]) - 5.5).abs() < 0.05);
    }

    #[test]
    fn focus_adorner_nudges_inside_scroll_viewport_and_clips_when_partially_scrolled_out() {
        let mut collector = SceneCollector::new(1);
        let viewport = Rect::new(0.0, 0.0, 200.0, 120.0);
        let scroll_clip_idx = collector.push_scroll_clip(
            GpuClipNode::from_aabb(viewport.to_min_max_array()),
            viewport,
        );

        let card_rect = Rect::new(100.0, 10.0, 100.0, 32.0);
        let layout_clip_idx = collector.push_clip(
            GpuClipNode::from_aabb(card_rect.to_min_max_array()),
            card_rect,
        );
        assert_ne!(scroll_clip_idx, layout_clip_idx);

        let flush_right_ctrl = Rect::new(120.0, 10.0, 80.0, 32.0);
        let out_a = WidgetOutput::default()
            .with_focus_visual(FocusVisualSpec::standard(flush_right_ctrl, 4.0));
        collector.push(201, out_a);

        let half_out_ctrl = Rect::new(20.0, 98.0, 80.0, 32.0);
        let out_b = WidgetOutput::default()
            .with_focus_visual(FocusVisualSpec::standard(half_out_ctrl, 4.0));
        collector.push(202, out_b);

        collector.pop_clip();
        collector.pop_clip();

        let adorner_a = collector.focus_adorner_span(201).expect("adorner A");
        assert_eq!(adorner_a[1].clip_idx, scroll_clip_idx);
        assert_eq!(adorner_a[1].local_pos, [118.5, 8.5]);
        assert_eq!(adorner_a[1].size, [81.5, 35.0]);

        let adorner_b = collector.focus_adorner_span(202).expect("adorner B");
        assert_eq!(adorner_b[1].clip_idx, scroll_clip_idx);
        assert_eq!(adorner_b[1].local_pos, [18.5, 96.5]);
        assert_eq!(adorner_b[1].size, [83.0, 35.0]);
    }

    #[test]
    fn focus_adorner_isolates_z_band_and_overlay_slices() {
        let mut collector = SceneCollector::new(1);

        let flow_rect = Rect::new(10.0, 10.0, 80.0, 32.0);
        let mut flow_out =
            WidgetOutput::default().with_focus_visual(FocusVisualSpec::standard(flow_rect, 4.0));
        flow_out
            .primitives
            .push(primitive::surface(flow_rect, 4.0, Token::CONTROL_FILL, 12));

        let popup_bounds = Rect::new(10.0, 50.0, 160.0, 100.0);
        let popup_item_rect = Rect::new(14.0, 54.0, 152.0, 32.0);
        let mut popup_surface = OverlaySurface::popover(301, popup_bounds);
        popup_surface
            .primitives
            .push(primitive::surface(popup_bounds, 8.0, Token::OVERLAY_BG, 0));
        let item_out = WidgetOutput::default()
            .with_focus_visual(FocusVisualSpec::standard(popup_item_rect, 4.0));
        popup_surface.append_child_output(302, item_out);
        flow_out.overlays.push(popup_surface);

        let popup2_surface = OverlaySurface::popover(303, Rect::new(20.0, 60.0, 140.0, 80.0));
        flow_out.overlays.push(popup2_surface);

        collector.push(300, flow_out);

        let flow_adorner = collector.focus_adorner_span(300).expect("flow adorner");
        assert_eq!(
            flow_adorner[0].depth_u16(),
            unbound_abi::LayerTier::FLOW_MAX - 1
        );
        assert_eq!(
            flow_adorner[1].depth_u16(),
            unbound_abi::LayerTier::FLOW_MAX
        );
        assert!(flow_adorner[1].depth_u16() < unbound_abi::LayerTier::TRANSIENT_POPUP_BASE);

        let popup1_z = collector.allocated_overlay_z(301).expect("popup1 z");
        let popup2_z = collector.allocated_overlay_z(303).expect("popup2 z");
        let popup1_adorner = collector.focus_adorner_span(301).expect("popup1 adorner");
        assert!(popup1_adorner[0].depth_u16() > popup1_z);
        assert!(popup1_adorner[1].depth_u16() < popup2_z);
        assert!(popup1_adorner[1].depth_u16() < unbound_abi::LayerTier::MODAL_STACK_BASE);
    }

    #[test]
    fn focus_adorner_syncs_on_update_owner_primitives_and_canvas_finalize() {
        let mut collector = SceneCollector::new(1);
        let rect_a = Rect::new(30.0, 30.0, 100.0, 32.0);

        let mut canvas_out = WidgetOutput::default().with_pass_layer(PassLayer::Canvas);
        canvas_out.primitives.push(primitive::surface(
            Rect::new(0.0, 0.0, 20.0, 20.0),
            0.0,
            Token::CANVAS_NODE,
            1,
        ));
        collector.push(400, canvas_out);

        let mut ui_out = WidgetOutput::default();
        ui_out
            .primitives
            .push(primitive::surface(rect_a, 4.0, Token::CONTROL_FILL, 10));
        collector.push(401, ui_out);
        assert!(collector.focus_adorner_span(401).is_none());

        let mut focused_out =
            WidgetOutput::default().with_focus_visual(FocusVisualSpec::composite(rect_a, 4.0));
        focused_out
            .primitives
            .push(primitive::surface(rect_a, 4.0, Token::CONTROL_HOVER, 10));
        assert!(collector.update_owner_primitives(401, focused_out));
        let len_after_focus = collector.primitives.len();
        let adorner = collector.focus_adorner_span(401).expect("adorner added");
        assert_eq!(adorner[1].local_pos, [24.5, 28.5]);
        assert!((adorner[0].opacity() - 1.0).abs() < 1e-3);
        assert!((adorner[1].opacity() - 1.0).abs() < 1e-3);

        let mut single_out = WidgetOutput::default()
            .with_focus_visual(FocusVisualSpec::slider(rect_a, 4.0).with_double_layer(false));
        single_out
            .primitives
            .push(primitive::surface(rect_a, 4.0, Token::CONTROL_HOVER, 10));
        assert!(collector.update_owner_primitives(401, single_out));
        assert_eq!(collector.primitives.len(), len_after_focus);
        let adorner = collector.focus_adorner_span(401).expect("adorner updated");
        assert_eq!(adorner[1].local_pos, [24.5, 30.0]);
        assert!((adorner[0].opacity() - 0.0).abs() < 1e-3);
        assert!((adorner[1].opacity() - 1.0).abs() < 1e-3);

        let canvas_count = collector.finalize_canvas_layer();
        assert_eq!(canvas_count, 1);
        let shifted = collector
            .focus_adorner_span(401)
            .expect("adorner span after canvas finalize");
        assert_eq!(
            shifted[1].border_token_or_tex as u16,
            Token::FOCUS_RING.raw()
        );

        let mut unfocused_out = WidgetOutput::default();
        unfocused_out
            .primitives
            .push(primitive::surface(rect_a, 4.0, Token::CONTROL_FILL, 10));
        assert!(collector.update_owner_primitives(401, unfocused_out));
        let hidden = collector
            .focus_adorner_span(401)
            .expect("adorner slot retained");
        assert!((hidden[0].opacity() - 0.0).abs() < 1e-3);
        assert!((hidden[1].opacity() - 0.0).abs() < 1e-3);
    }

    #[test]
    fn scene_collector_incremental_semantic_diff_across_frames() {
        let mut collector = SceneCollector::default();

        collector.begin_frame(1);
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Button,
                "Confirm",
                Rect::new(0.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.upsert_semantic(
            11,
            A11yNode::new(
                accesskit::Role::Button,
                "Cancel",
                Rect::new(90.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.end_semantic_frame();
        let u1 = collector
            .semantics
            .take_accessibility_update(1.5, "Dialog", (400.0, 200.0))
            .expect("frame 1 full tree");
        assert!(u1.tree.is_some());
        assert_eq!(u1.nodes.len(), 3);

        collector.begin_frame(1);
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Button,
                "Confirm",
                Rect::new(0.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.upsert_semantic(
            11,
            A11yNode::new(
                accesskit::Role::Button,
                "Cancel",
                Rect::new(90.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.end_semantic_frame();
        assert!(
            collector
                .semantics
                .take_accessibility_update(1.5, "Dialog", (400.0, 200.0))
                .is_none()
        );

        collector.begin_frame(1);
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Button,
                "Confirm",
                Rect::new(0.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.end_semantic_frame();
        assert!(collector.semantics.get(11).is_none());
        let u3 = collector
            .semantics
            .take_accessibility_update(1.5, "Dialog", (400.0, 200.0))
            .expect("frame 3 parent delta");
        assert!(u3.tree.is_none());
        assert_eq!(u3.nodes.len(), 1);
        assert_eq!(u3.nodes[0].0, accesskit::NodeId(1));
    }

    #[test]
    fn collector_begin_frame_preserves_semantics_and_skips_unchanged_hierarchy() {
        let loc = core::panic::Location::caller();
        let mut world = UiWorld::new();
        let root = world.root();
        let group = world.insert(root, unbound_abi::RawNodeDesc::container().key(10), loc);
        let _btn_a = world.insert(group, unbound_abi::RawNodeDesc::container().key(20), loc);
        let _btn_b = world.insert(group, unbound_abi::RawNodeDesc::container().key(30), loc);

        let mut collector = SceneCollector::new(1);
        collector.begin_frame(1);
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Group,
                "Toolbar",
                Rect::new(0.0, 0.0, 200.0, 40.0),
            ),
        );
        collector.upsert_semantic(
            20,
            A11yNode::new(
                accesskit::Role::Button,
                "Run",
                Rect::new(0.0, 0.0, 80.0, 32.0),
            ),
        );
        collector.upsert_semantic(
            30,
            A11yNode::new(
                accesskit::Role::Button,
                "Stop",
                Rect::new(90.0, 0.0, 80.0, 32.0),
            ),
        );
        assert!(collector.rebuild_semantic_hierarchy_if_needed(&world, true));
        assert!(!collector.semantics.end_frame());

        assert_eq!(collector.semantics.children_of(1), &[10]);
        assert_eq!(collector.semantics.children_of(10), &[20, 30]);
        let initial = collector
            .semantics
            .take_update()
            .expect("first frame must emit full AccessKit snapshot");
        assert!(initial.tree.is_some());
        assert!(collector.semantics.is_initialized());

        collector.begin_frame(1);
        assert!(collector.semantics.is_initialized());
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Group,
                "Toolbar",
                Rect::new(0.0, 0.0, 200.0, 40.0),
            ),
        );
        collector.upsert_semantic(
            20,
            A11yNode::new(
                accesskit::Role::Button,
                "Run",
                Rect::new(0.0, 0.0, 80.0, 32.0),
            ),
        );
        collector.upsert_semantic(
            30,
            A11yNode::new(
                accesskit::Role::Button,
                "Stop",
                Rect::new(90.0, 0.0, 80.0, 32.0),
            ),
        );
        assert!(!collector.rebuild_semantic_hierarchy_if_needed(&world, false));
        assert!(!collector.semantics.end_frame());
        assert!(collector.semantics.take_update().is_none());

        let mut baseline = SceneCollector::new(1);
        baseline.reset(1);
        baseline.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Group,
                "Toolbar",
                Rect::new(0.0, 0.0, 200.0, 40.0),
            ),
        );
        baseline.upsert_semantic(
            20,
            A11yNode::new(
                accesskit::Role::Button,
                "Run",
                Rect::new(0.0, 0.0, 80.0, 32.0),
            ),
        );
        baseline.upsert_semantic(
            30,
            A11yNode::new(
                accesskit::Role::Button,
                "Stop",
                Rect::new(90.0, 0.0, 80.0, 32.0),
            ),
        );
        baseline.rebuild_semantic_hierarchy(&world);
        assert_eq!(
            collector.semantics.children_of(1),
            baseline.semantics.children_of(1)
        );
        assert_eq!(
            collector.semantics.children_of(10),
            baseline.semantics.children_of(10)
        );
    }

    #[test]
    fn concentric_outset_radius_enforces_sharp_zero_and_scales_superellipse() {
        let sharp_preset = CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });
        assert_eq!(concentric_outset_radius(8.0, 2.0, sharp_preset), 0.0);
        assert_eq!(
            resolve_concentric_outset_radii([8.0; 4], 2.0, sharp_preset).0,
            [0.0; 4]
        );

        let none_scale = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::None,
            ..CornerSettings::default()
        });
        assert_eq!(concentric_outset_radius(8.0, 2.0, none_scale), 0.0);
        assert_eq!(
            resolve_concentric_outset_radii([8.0, 4.0, 8.0, 4.0], 3.0, none_scale).0,
            [0.0; 4]
        );

        let xiaomi_generous = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });
        let (radii, corner_n) =
            resolve_concentric_outset_radii([8.0, 4.0, 0.0, 0.0], 3.5, xiaomi_generous);
        assert!((radii[0] - 15.5).abs() < 1e-4);
        assert!((radii[1] - 9.5).abs() < 1e-4);
        assert_eq!(radii[2], 0.0);
        assert_eq!(radii[3], 0.0);
        assert!((corner_n - xiaomi_generous.settings.effective_n()).abs() < 1e-4);
        assert!((corner_n - 3.0).abs() < 0.05);

        assert_eq!(
            concentric_outset_radius(f32::NAN, 2.0, xiaomi_generous),
            0.0
        );
        assert_eq!(
            concentric_outset_radius(4.0, f32::INFINITY, xiaomi_generous),
            4.0
        );
    }

    #[test]
    fn focus_ring_and_outset_outline_read_theme_state_and_keep_dual_track_isolation() {
        let mut theme = ThemeState::default();
        assert!(theme.set_outline_settings(OutlineSettings {
            primary_width: 3.0,
            outset_gap: 1.5,
        }));
        let xiaomi_generous = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });

        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&theme);
        collector.set_corner_context(xiaomi_generous);

        let items_desc = ItemsViewDesc::new(Rect::new(10.0, 20.0, 320.0, 120.0), 6)
            .grid(3)
            .selected(2);
        let item_rect = items_desc.item_rect(2).expect("selected item 2");
        let focused_ctrl = ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        };
        let items_out = emit_items_view(101, &items_desc, focused_ctrl, &mut []);
        collector.push(101, items_out);

        let body = collector.span(101).expect("items view body span");
        let selected_card = body[1 + 2 * 2];
        assert_eq!(selected_card.border_width, f32_to_f16(1.0));
        let outline = body[1 + 2 * 2 + 1];
        assert_eq!(outline.prim_type(), PrimType::Stroke);
        assert_eq!(outline.border_token_or_tex, u32::from(Token::PRIMARY.raw()));
        assert!((f16_to_f32(outline.border_width) - 3.0).abs() < 0.02);
        assert!((outline.opacity() - 1.0).abs() < 0.01);
        assert!((outline.local_pos[0] - (item_rect.origin.x - 4.5)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (item_rect.origin.y - 4.5)).abs() < 1e-3);
        assert!((outline.size[0] - (item_rect.size.x + 9.0)).abs() < 1e-3);
        assert!((outline.size[1] - (item_rect.size.y + 9.0)).abs() < 1e-3);
        let expected_item_r = 4.0 * 1.5 + 4.5;
        assert!((f16_to_f32(outline.corner_radii[0]) - expected_item_r).abs() < 0.08);
        assert!((outline.corner_n() - xiaomi_generous.settings.effective_n()).abs() < 0.05);

        let adorner = collector
            .focus_adorner_span(101)
            .expect("items view focus adorner");
        assert_eq!(adorner.len(), 2);
        let inner_ring = adorner[0];
        let outer_ring = adorner[1];
        assert_eq!(
            (inner_ring.prim_type_and_flags >> 16)
                & u32::from(unbound_gpu::data::PrimFlags::SUB_ELEMENT_MASK.0),
            unbound_gpu::data::SubElement::FocusRing as u32
        );
        assert_eq!(
            (outer_ring.prim_type_and_flags >> 16)
                & u32::from(unbound_gpu::data::PrimFlags::SUB_ELEMENT_MASK.0),
            unbound_gpu::data::SubElement::FocusRing as u32
        );
        assert_eq!(
            inner_ring.border_token_or_tex as u16,
            Token::FOCUS_RING_INNER.raw()
        );
        assert_eq!(
            outer_ring.border_token_or_tex as u16,
            Token::FOCUS_RING.raw()
        );
        assert!((f16_to_f32(inner_ring.border_width) - 1.5).abs() < 0.02);
        assert!((f16_to_f32(outer_ring.border_width) - 3.0).abs() < 0.02);
        assert!((f16_to_f32(outer_ring.corner_radii[0]) - 18.0).abs() < 0.1);
        assert!((f16_to_f32(inner_ring.corner_radii[0]) - 15.0).abs() < 0.1);
        assert!((outer_ring.corner_n() - xiaomi_generous.settings.effective_n()).abs() < 0.05);
        assert!((inner_ring.corner_n() - xiaomi_generous.settings.effective_n()).abs() < 0.05);

        let mut policy_collector = SceneCollector::new(1);
        policy_collector.set_outline_from_theme(&theme);
        policy_collector.set_corner_context(xiaomi_generous);
        policy_collector.set_focus_visual_policy(FocusVisualPolicy::Never);
        policy_collector.push(
            102,
            emit_items_view(102, &items_desc, focused_ctrl, &mut []),
        );
        assert!(policy_collector.focus_adorner_span(102).is_none());
        let policy_body = policy_collector.span(102).expect("policy body span");
        let policy_outline = policy_body[1 + 2 * 2 + 1];
        assert!((policy_outline.opacity() - 1.0).abs() < 0.01);
        assert_eq!(
            policy_outline.border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );

        let router = Router::default();
        let auto_hidden = ControlState::resolve_with_focus_policy(
            9,
            &router,
            Some(9),
            false,
            FocusVisualPolicy::Auto,
            false,
            true,
        );
        assert!(auto_hidden.selected);
        assert!(!auto_hidden.focus_visible);
        let always_visible = ControlState::resolve_with_focus_policy(
            9,
            &router,
            Some(9),
            false,
            FocusVisualPolicy::Always,
            false,
            true,
        );
        assert!(always_visible.selected);
        assert!(always_visible.focus_visible);
    }

    #[test]
    fn focused_switch_and_sharp_mode_follow_theme_outline_metrics_in_scene() {
        let mut theme = ThemeState::default();
        assert!(theme.set_outline_settings(OutlineSettings {
            primary_width: 4.0,
            outset_gap: 2.0,
        }));
        let sharp_corner = CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });

        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&theme);
        collector.set_corner_context(sharp_corner);

        let switch_desc = SwitchDesc::new(Rect::new(20.0, 20.0, 88.0, 28.0), "Toggle");
        let switch_out = crate::switch::emit_switch(
            201,
            &switch_desc,
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &[],
            SwitchTokens::standard(),
        );
        collector.push(201, switch_out);

        let adorner = collector
            .focus_adorner_span(201)
            .expect("switch focus adorner");
        assert!((f16_to_f32(adorner[0].border_width) - 2.0).abs() < 0.02);
        assert!((f16_to_f32(adorner[1].border_width) - 4.0).abs() < 0.02);
        assert_eq!(adorner[1].local_pos, [8.0, 12.0]);
        assert_eq!(adorner[1].size, [112.0, 44.0]);
        assert_eq!(adorner[0].corner_radii, [0; 4]);
        assert_eq!(adorner[1].corner_radii, [0; 4]);

        let card_rect = Rect::new(20.0, 80.0, 240.0, 72.0);
        let card_desc = FeatureCardDesc::new("Title", "Subtitle", FluentIcon::Sparkles)
            .with_rect(card_rect)
            .selected(true);
        let card_out = emit_feature_card(202, &card_desc, ControlState::default(), &[], &[]);
        collector.push(202, card_out);
        let card_span = collector.span(202).expect("feature card span");
        let card_outline = card_span
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("feature card outset outline");
        assert!((f16_to_f32(card_outline.border_width) - 3.0).abs() < 0.02);
        assert!((card_outline.local_pos[0] - (card_rect.origin.x - 5.0)).abs() < 1e-3);
        assert!((card_outline.local_pos[1] - (card_rect.origin.y - 5.0)).abs() < 1e-3);
        assert_eq!(card_outline.corner_radii, [0; 4]);
    }

    #[test]
    fn apply_corner_to_clip_resets_rounded_clip_to_sentinel_when_zeroed() {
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
            let outer_rect = Rect::new(10.0, 20.0, 300.0, 120.0);
            let inner_rect = Rect::new(20.0, 30.0, 260.0, 90.0);
            let mut clip = rounded_clip(outer_rect, 6.0);
            clip.rounded_clip_1 = inner_rect.to_center_half();
            clip.radii_1 = [f32_to_f16(4.0); 4];

            apply_corner_to_clip(&mut clip, corner);
            assert_eq!(clip.radii_0, [0; 4]);
            assert_eq!(clip.radii_1, [0; 4]);
            assert_eq!(clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

            let mut exempt = rounded_clip(outer_rect, 6.0);
            exempt.set_corner_exempt(true);
            let before_rect = exempt.rounded_clip_0;
            let before_radii = exempt.radii_0;
            apply_corner_to_clip(&mut exempt, corner);
            assert_eq!(exempt.rounded_clip_0, before_rect);
            assert_eq!(exempt.radii_0, before_radii);
        }
    }

    #[test]
    fn transform_clip_node_transforms_finite_rounded_slots_even_when_radii_zero() {
        let rect0 = Rect::new(16.0, 320.0, 280.0, 68.0);
        let rect1 = Rect::new(24.0, 340.0, 260.0, 48.0);
        let mut node = GpuClipNode::from_aabb(rect0.to_min_max_array());
        node.rounded_clip_0 = rect0.to_center_half();
        node.rounded_clip_1 = rect1.to_center_half();
        node.radii_0 = [0; 4];
        node.radii_1 = [0; 4];

        let affine = unbound_math::Affine2::translation(Vec2::new(0.0, -200.0));
        let transformed = transform_clip_node(node, &affine);
        assert_eq!(transformed.aabb_clip, [16.0, 120.0, 296.0, 188.0]);
        assert_eq!(
            transformed.rounded_clip_0,
            Rect::new(16.0, 120.0, 280.0, 68.0).to_center_half()
        );
        assert_eq!(
            transformed.rounded_clip_1,
            Rect::new(24.0, 140.0, 260.0, 48.0).to_center_half()
        );

        let sentinel_node = GpuClipNode::from_aabb(rect0.to_min_max_array());
        let transformed_sentinel = transform_clip_node(sentinel_node, &affine);
        assert_eq!(transformed_sentinel.rounded_clip_0, NOOP_ROUNDED_CLIP);
        assert_eq!(transformed_sentinel.rounded_clip_1, NOOP_ROUNDED_CLIP);
    }

    #[test]
    fn sharp_mode_under_scroll_keeps_clip_nodes_and_expander_content_visible() {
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
            let mut collector = SceneCollector::new(1);
            collector.set_corner_context(corner);

            let viewport = Rect::new(0.0, 100.0, 800.0, 600.0);
            collector.push_scroll_clip(
                GpuClipNode::from_aabb(viewport.to_min_max_array()),
                viewport,
            );
            let mut scroll_tf = GpuTransform::IDENTITY;
            scroll_tf.translation = [0.0, -240.0];
            collector.push_transform(scroll_tf);

            let expander_rect = Rect::new(24.0, 400.0, 600.0, 220.0);
            let card_clip_idx = collector.push_clip_with_kind(
                rounded_clip(expander_rect, 4.0),
                expander_rect,
                ClipKind::Layout,
            );
            let card_clip = collector.clips[card_clip_idx as usize];
            assert_eq!(card_clip.aabb_clip, [24.0, 160.0, 624.0, 380.0]);
            assert_eq!(card_clip.radii_0, [0; 4]);
            assert_eq!(card_clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(card_clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

            let body_rect = Rect::new(24.0, 468.0, 600.0, 152.0);
            let body_clip_idx = collector.push_clip_with_kind(
                rounded_clip(body_rect, 3.0),
                body_rect,
                ClipKind::Layout,
            );
            let body_clip = collector.clips[body_clip_idx as usize];
            assert_eq!(body_clip.aabb_clip, [24.0, 228.0, 624.0, 380.0]);
            assert_eq!(body_clip.radii_0, [0; 4]);
            assert_eq!(body_clip.radii_1, [0; 4]);
            assert_eq!(body_clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(body_clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

            let mut inner_out = WidgetOutput::default();
            inner_out.primitives.push(GpuPrimitiveInstance {
                clip_idx: CLIP_NONE,
                local_pos: [40.0, 480.0],
                size: [200.0, 24.0],
                ..Default::default()
            });
            collector.push(501, inner_out);
            let inner_prim = collector.span(501).expect("expander inner primitive")[0];
            assert_eq!(inner_prim.clip_idx, body_clip_idx);
            let scrolled_y = inner_prim.local_pos[1] + scroll_tf.translation[1];
            assert!(scrolled_y >= body_clip.aabb_clip[1] && scrolled_y < body_clip.aabb_clip[3]);

            collector.pop_clip();
            collector.pop_clip();

            let local_rect = Rect::new(32.0, 500.0, 300.0, 80.0);
            let mut local_out = WidgetOutput::default();
            let local_idx = local_out.push_clip(rounded_clip(local_rect, 8.0));
            local_out.primitives.push(GpuPrimitiveInstance {
                clip_idx: local_idx,
                local_pos: [40.0, 510.0],
                size: [120.0, 30.0],
                ..Default::default()
            });
            collector.push(502, local_out);
            let pushed_local_clip =
                collector.clips[collector.span(502).expect("local clip prim")[0].clip_idx as usize];
            assert_eq!(pushed_local_clip.aabb_clip, [32.0, 260.0, 332.0, 340.0]);
            assert_eq!(pushed_local_clip.radii_0, [0; 4]);
            assert_eq!(pushed_local_clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(pushed_local_clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

            let overlay_bounds = Rect::new(40.0, 520.0, 220.0, 120.0);
            let mut overlay = OverlaySurface::popover(601, overlay_bounds);
            let sharp_overlay_clip = rounded_clip(overlay_bounds, 8.0);
            let mut exempt_finite_clip = GpuClipNode::from_aabb(overlay_bounds.to_min_max_array());
            exempt_finite_clip.rounded_clip_0 = overlay_bounds.to_center_half();
            exempt_finite_clip.rounded_clip_1 =
                Rect::new(48.0, 528.0, 200.0, 100.0).to_center_half();
            exempt_finite_clip.set_corner_exempt(true);
            overlay.clips.push(sharp_overlay_clip);
            overlay.clips.push(exempt_finite_clip);
            overlay.primitives.push(GpuPrimitiveInstance {
                clip_idx: 0,
                ..Default::default()
            });
            overlay.primitives.push(GpuPrimitiveInstance {
                clip_idx: 1,
                ..Default::default()
            });
            let clips_before_overlay = collector.clips.len();
            let mut host_out = WidgetOutput::default();
            host_out.overlays.push(overlay);
            collector.push(503, host_out);

            let resolved_sharp_overlay = collector.clips[clips_before_overlay];
            assert_eq!(
                resolved_sharp_overlay.aabb_clip,
                [40.0, 280.0, 260.0, 400.0]
            );
            assert_eq!(resolved_sharp_overlay.radii_0, [0; 4]);
            assert_eq!(resolved_sharp_overlay.rounded_clip_0, NOOP_ROUNDED_CLIP);

            let resolved_exempt_overlay = collector.clips[clips_before_overlay + 1];
            assert_eq!(
                resolved_exempt_overlay.aabb_clip,
                [40.0, 280.0, 260.0, 400.0]
            );
            assert_eq!(
                resolved_exempt_overlay.rounded_clip_0,
                Rect::new(40.0, 280.0, 220.0, 120.0).to_center_half()
            );
            assert_eq!(
                resolved_exempt_overlay.rounded_clip_1,
                Rect::new(48.0, 288.0, 200.0, 100.0).to_center_half()
            );

            collector.pop_transform();
            collector.pop_clip();
        }
    }

    #[test]
    fn apply_corner_to_clip_normalizes_preexisting_zero_radii_finite_slots() {
        let finite_0 = [100.0, 120.0, 80.0, 40.0];
        let finite_1 = [110.0, 130.0, 60.0, 30.0];

        for preset in [CornerPreset::CssRound, CornerPreset::Sharp] {
            let corner = CornerContext::new(CornerSettings {
                preset,
                radius_scale: CornerRadiusScale::Standard,
                ..CornerSettings::default()
            });
            let mut clip = GpuClipNode::from_aabb([20.0, 80.0, 180.0, 160.0]);
            clip.rounded_clip_0 = finite_0;
            clip.rounded_clip_1 = finite_1;
            clip.radii_0 = [0; 4];
            clip.radii_1 = [0; 4];
            apply_corner_to_clip(&mut clip, corner);
            assert_eq!(clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(clip.rounded_clip_1, NOOP_ROUNDED_CLIP);
        }

        let mut exempt = GpuClipNode::from_aabb([20.0, 80.0, 180.0, 160.0]).with_corner_exempt();
        exempt.rounded_clip_0 = finite_0;
        exempt.rounded_clip_1 = finite_1;
        apply_corner_to_clip(
            &mut exempt,
            CornerContext::new(CornerSettings {
                preset: CornerPreset::Sharp,
                ..CornerSettings::default()
            }),
        );
        assert_eq!(exempt.rounded_clip_0, finite_0);
        assert_eq!(exempt.rounded_clip_1, finite_1);
    }

    #[test]
    fn push_backdrop_applies_transform_clip_intersection_and_opacity() {
        let mut collector = SceneCollector::new(1);
        let clip_bounds = Rect::new(50.0, 100.0, 200.0, 150.0);
        collector.push_clip(
            GpuClipNode::from_aabb(clip_bounds.to_min_max_array()),
            clip_bounds,
        );
        let mut tf = GpuTransform::IDENTITY;
        tf.translation = [10.0, -20.0];
        collector.push_transform(tf);
        collector.push_opacity(0.5);
        collector.push_opacity(0.8);

        let mut req =
            BackdropRequest::new(101, Rect::new(30.0, 100.0, 180.0, 100.0), 24.0).expect("valid");
        req.opacity = 0.5;
        collector.push_backdrop(req);

        assert_eq!(collector.backdrops.len(), 1);
        let pushed = collector.backdrops[0];
        assert_eq!(pushed.rect, Rect::new(50.0, 100.0, 170.0, 80.0));
        assert!((pushed.opacity - 0.2).abs() < 1e-5);

        collector.pop_opacity();
        collector.pop_opacity();
        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn push_backdrop_skips_when_clipped_empty_or_touching_edge() {
        let mut collector = SceneCollector::new(1);
        let clip_bounds = Rect::new(50.0, 100.0, 200.0, 150.0);
        collector.push_clip(
            GpuClipNode::from_aabb(clip_bounds.to_min_max_array()),
            clip_bounds,
        );
        let mut tf = GpuTransform::IDENTITY;
        tf.translation = [0.0, -60.0];
        collector.push_transform(tf);

        let disjoint =
            BackdropRequest::new(201, Rect::new(60.0, 100.0, 100.0, 50.0), 20.0).expect("valid");
        collector.push_backdrop(disjoint);

        let touching =
            BackdropRequest::new(202, Rect::new(60.0, 100.0, 100.0, 60.0), 20.0).expect("valid");
        collector.push_backdrop(touching);

        assert!(collector.backdrops.is_empty());

        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn push_surface_chrome_backdrop_avoids_double_transform_and_syncs_clip_opacity() {
        let mut collector = SceneCollector::new(1);
        let clip_bounds = Rect::new(100.0, 100.0, 200.0, 120.0);
        collector.push_clip(
            GpuClipNode::from_aabb(clip_bounds.to_min_max_array()),
            clip_bounds,
        );
        let mut tf = GpuTransform::IDENTITY;
        tf.translation = [0.0, -12.0];
        collector.push_transform(tf);
        collector.push_opacity(0.6);

        let mut out = WidgetOutput::default();
        out.surfaces.push(SurfaceChrome::overlay(
            Rect::new(100.0, 100.0, 160.0, 100.0),
            900,
        ));
        collector.push(301, out);

        assert_eq!(collector.backdrops.len(), 1);
        let pushed = collector.backdrops[0];
        assert_eq!(pushed.rect, Rect::new(100.0, 100.0, 160.0, 88.0));
        assert!((pushed.opacity - 0.6).abs() < 1e-5);

        collector.pop_opacity();
        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn push_overlay_surface_backdrop_applies_offset_bounds_clip_opacity_and_skips_empty() {
        let mut collector = SceneCollector::new(1);
        let tiny_ancestor_clip = Rect::new(0.0, 0.0, 20.0, 20.0);
        collector.push_clip(
            GpuClipNode::from_aabb(tiny_ancestor_clip.to_min_max_array()),
            tiny_ancestor_clip,
        );
        let mut tf = GpuTransform::IDENTITY;
        tf.translation = [15.0, -12.0];
        collector.push_transform(tf);
        collector.push_opacity(0.25);

        let overlay_bounds = Rect::new(100.0, 100.0, 160.0, 100.0);
        let oversized_backdrop_rect = Rect::new(100.0, 80.0, 160.0, 100.0);
        let mut backdrop = BackdropRequest::new(401, oversized_backdrop_rect, 24.0).expect("valid");
        backdrop.opacity = 0.8;
        let overlay = OverlaySurface::popover(401, overlay_bounds).with_backdrop(backdrop);
        let mut host = WidgetOutput::default();
        host.overlays.push(overlay);
        collector.push(400, host);

        assert_eq!(collector.backdrops.len(), 1);
        let pushed = collector.backdrops[0];
        assert_eq!(pushed.rect, Rect::new(115.0, 88.0, 160.0, 80.0));
        assert!((pushed.opacity - 0.2).abs() < 1e-5);
        assert_eq!(
            pushed.z,
            collector
                .allocated_overlay_z(401)
                .expect("allocated overlay z")
        );

        let outside_backdrop =
            BackdropRequest::new(402, Rect::new(100.0, 20.0, 160.0, 60.0), 24.0).expect("valid");
        let outside_overlay =
            OverlaySurface::popover(402, overlay_bounds).with_backdrop(outside_backdrop);
        let mut host_empty = WidgetOutput::default();
        host_empty.overlays.push(outside_overlay);
        collector.push(403, host_empty);
        assert_eq!(collector.backdrops.len(), 1);

        collector.push_opacity(0.0);
        let zero_backdrop = BackdropRequest::new(404, overlay_bounds, 24.0).expect("valid");
        let zero_overlay =
            OverlaySurface::popover(404, overlay_bounds).with_backdrop(zero_backdrop);
        let mut host_zero = WidgetOutput::default();
        host_zero.overlays.push(zero_overlay);
        collector.push(405, host_zero);
        assert_eq!(collector.backdrops.len(), 2);
        assert_eq!(collector.backdrops[1].opacity, 0.0);

        collector.pop_opacity();
        collector.pop_opacity();
        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn visual_clip_and_transform_sync_backdrop_without_drifting_hit_region() {
        let mut collector = SceneCollector::new(1);
        let panel_rect = Rect::new(80.0, 120.0, 200.0, 160.0);
        let shadow_clip = Rect::new(48.0, 120.0, 264.0, 192.0);
        collector.push_visual_clip(
            GpuClipNode::from_aabb(shadow_clip.to_min_max_array()),
            shadow_clip,
        );
        collector.push_visual_transform(GpuTransform::from_affine(
            unbound_math::Affine2::translation(Vec2::new(0.0, -12.0)),
        ));
        collector.push_opacity(0.5);

        collector.push_clip(
            GpuClipNode::from_aabb(panel_rect.to_min_max_array()),
            panel_rect,
        );
        let item_rect = Rect::new(80.0, 240.0, 200.0, 40.0);
        let out = WidgetOutput {
            hit: Some(HitRegion::new(
                501,
                unbound_input::HitLayer::PageChrome,
                100,
                item_rect,
            )),
            ..Default::default()
        };
        collector.push(501, out);
        let backdrop = BackdropRequest::new(500, panel_rect, 24.0).expect("valid backdrop");
        collector.push_backdrop(backdrop);

        collector.pop_clip();
        collector.pop_opacity();
        collector.pop_transform();
        collector.pop_clip();

        assert_eq!(collector.regions.len(), 1);
        assert_eq!(collector.regions[0].bounds, item_rect);
        assert_eq!(collector.backdrops.len(), 1);
        assert_eq!(
            collector.backdrops[0].rect,
            Rect::new(80.0, 120.0, 200.0, 148.0)
        );
        assert!((collector.backdrops[0].opacity - 0.5).abs() < 1e-5);
    }

    #[test]
    fn enforce_backdrop_tier_budget_downgrades_overflow_high_surfaces_to_solid() {
        let mut collector = SceneCollector::new(1);
        collector.set_surface_context(SurfaceContext {
            theme: unbound_theme::ThemeKind::Light,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });

        let specs = [
            (
                60u64,
                SurfaceRole::Overlay,
                1600u16,
                Rect::new(60.0, 60.0, 220.0, 140.0),
                12.0_f32,
            ),
            (
                10u64,
                SurfaceRole::Panel,
                100u16,
                Rect::new(10.0, 10.0, 200.0, 120.0),
                8.0_f32,
            ),
            (
                50u64,
                SurfaceRole::Overlay,
                1400u16,
                Rect::new(50.0, 50.0, 210.0, 130.0),
                10.0_f32,
            ),
            (
                20u64,
                SurfaceRole::Panel,
                200u16,
                Rect::new(20.0, 20.0, 200.0, 120.0),
                8.0_f32,
            ),
            (
                40u64,
                SurfaceRole::Overlay,
                1200u16,
                Rect::new(40.0, 40.0, 200.0, 120.0),
                8.0_f32,
            ),
            (
                30u64,
                SurfaceRole::Overlay,
                300u16,
                Rect::new(30.0, 30.0, 200.0, 120.0),
                8.0_f32,
            ),
        ];
        for (node, role, z, rect, radius) in specs {
            let chrome = SurfaceChrome::new(role, rect, z)
                .with_node(node)
                .with_radius(radius)
                .with_border_width(2.0);
            collector.push(node, WidgetOutput::default().with_surface(chrome));
        }

        let before_50 = collector.primitives[collector.node_spans[&50u64].0 as usize];
        let before_60 = collector.primitives[collector.node_spans[&60u64].0 as usize];
        assert_ne!(before_50.corner_radii, [0; 4]);
        assert_ne!(before_60.corner_radii, [0; 4]);
        assert_ne!(before_50.border_width, 0);
        assert_ne!(before_60.border_width, 0);

        let downgraded = collector.enforce_backdrop_tier_budget();
        assert_eq!(downgraded, 2);
        assert_eq!(collector.backdrops.len(), unbound_gpu::MAX_BACKDROP_TIERS);
        let mut kept_z: Vec<u16> = collector.backdrops.iter().map(|b| b.z).collect();
        kept_z.sort_unstable();
        assert_eq!(kept_z, vec![100, 200, 300, 1200]);

        for (node, expected_z, expected_rect, before_prim) in [
            (
                50u64,
                1400u16,
                Rect::new(50.0, 50.0, 210.0, 130.0),
                before_50,
            ),
            (
                60u64,
                1600u16,
                Rect::new(60.0, 60.0, 220.0, 140.0),
                before_60,
            ),
        ] {
            let (s, e) = collector.node_spans[&node];
            let base = collector.primitives[s as usize];
            assert_eq!(base.depth_u16(), expected_z);
            assert_eq!(
                base.fill_token_or_uv,
                u32::from(Token::ACRYLIC_FALLBACK.raw())
            );
            assert!((base.opacity() - 1.0).abs() < 1e-3);
            assert_eq!(
                base.local_pos,
                [expected_rect.origin.x, expected_rect.origin.y]
            );
            assert_eq!(base.size, [expected_rect.size.x, expected_rect.size.y]);
            assert_eq!(base.corner_radii, before_prim.corner_radii);
            assert_eq!(base.border_width, before_prim.border_width);
            assert_eq!(base.border_token_or_tex, before_prim.border_token_or_tex);
            if e - s > 1 {
                assert_eq!(collector.primitives[s as usize + 1].opacity(), 0.0);
            }
            let audit = collector
                .overlay_surface_audits
                .iter()
                .find(|a| a.node == node)
                .expect("overlay audit record");
            assert!((audit.resolved_fill_opacity - 1.0).abs() < 1e-3);
        }

        let (s40, _) = collector.node_spans[&40u64];
        let base40 = collector.primitives[s40 as usize];
        assert_eq!(
            base40.fill_token_or_uv,
            u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
        );
        assert!(base40.opacity() < 0.5);

        assert_eq!(collector.enforce_backdrop_tier_budget(), 0);
    }

    #[test]
    fn enforce_backdrop_tier_budget_is_noop_when_distinct_tiers_within_limit() {
        let mut collector = SceneCollector::new(1);
        collector.set_surface_context(SurfaceContext::default().with_supports_backdrop(true));
        for (idx, z) in [100u16, 100, 200, 300, 1200, 1200].into_iter().enumerate() {
            let node = 100 + idx as u64;
            let chrome = SurfaceChrome::overlay(Rect::new(idx as f32 * 40.0, 20.0, 120.0, 80.0), z)
                .with_node(node);
            collector.push(node, WidgetOutput::default().with_surface(chrome));
        }
        assert_eq!(collector.enforce_backdrop_tier_budget(), 0);
        assert_eq!(collector.backdrops.len(), 6);
    }

    #[test]
    fn scene_collector_with_opaque_surface_supports_nesting_and_stamps_all_paths() {
        let mut collector = SceneCollector::new(1);
        let flag_bit = unbound_gpu::data::PrimFlags::OPAQUE_SURFACE.bits();
        let has_opaque_flag = |prim: &GpuPrimitiveInstance| {
            (((prim.prim_type_and_flags >> 16) as u16) & flag_bit) != 0
        };

        assert!(!collector.in_opaque_surface_scope());
        let mut out_outside = WidgetOutput::default();
        out_outside.primitives.push(primitive::surface(
            Rect::new(0.0, 0.0, 80.0, 32.0),
            4.0,
            Token::SURFACE,
            10,
        ));
        collector.push(10, out_outside);

        collector.with_opaque_surface(|c| {
            assert!(c.in_opaque_surface_scope());
            let mut outer = WidgetOutput::default();
            outer.primitives.push(primitive::surface(
                Rect::new(0.0, 40.0, 80.0, 32.0),
                4.0,
                Token::CARD_BG,
                11,
            ));
            c.push(11, outer);

            c.with_opaque_surface(|inner| {
                assert!(inner.in_opaque_surface_scope());
                let appended = [primitive::surface(
                    Rect::new(0.0, 80.0, 80.0, 32.0),
                    4.0,
                    Token::CONTROL_FILL,
                    12,
                )];
                inner.append_scene(&appended, &[GpuTransform::IDENTITY], &[], &[]);

                let mut canvas_out = WidgetOutput::default().with_pass_layer(PassLayer::Canvas);
                canvas_out.primitives.push(primitive::surface(
                    Rect::new(0.0, 120.0, 80.0, 32.0),
                    4.0,
                    Token::SURFACE,
                    13,
                ));
                inner.push(13, canvas_out);

                let mut ov = OverlaySurface::menu(99, Rect::new(10.0, 10.0, 60.0, 40.0));
                ov.primitives.push(primitive::surface(
                    Rect::new(10.0, 10.0, 60.0, 40.0),
                    4.0,
                    Token::SURFACE_RAISED,
                    14,
                ));
                let mut host = WidgetOutput::default();
                host.overlays.push(ov);
                inner.push(14, host);
            });

            assert!(c.in_opaque_surface_scope());
            let mut after_inner = WidgetOutput::default();
            after_inner.primitives.push(primitive::surface(
                Rect::new(0.0, 160.0, 80.0, 32.0),
                4.0,
                Token::SURFACE,
                15,
            ));
            c.push(15, after_inner);
        });

        assert!(!collector.in_opaque_surface_scope());
        let mut after_outer = WidgetOutput::default();
        after_outer.primitives.push(primitive::surface(
            Rect::new(0.0, 200.0, 80.0, 32.0),
            4.0,
            Token::SURFACE,
            16,
        ));
        collector.push(16, after_outer);

        assert!(!has_opaque_flag(&collector.primitives[0]));
        assert!(has_opaque_flag(&collector.primitives[1]));
        assert!(has_opaque_flag(&collector.primitives[2]));
        assert!(has_opaque_flag(&collector.primitives[3]));
        assert!(has_opaque_flag(&collector.primitives[4]));
        assert!(!has_opaque_flag(&collector.primitives[5]));
        assert_eq!(collector.canvas_primitives.len(), 1);
        assert!(has_opaque_flag(&collector.canvas_primitives[0]));
    }

    #[test]
    fn scene_collector_with_opaque_surface_restores_depth_on_panic() {
        let mut collector = SceneCollector::new(1);
        let flag_bit = unbound_gpu::data::PrimFlags::OPAQUE_SURFACE.bits();
        let has_opaque_flag = |prim: &GpuPrimitiveInstance| {
            (((prim.prim_type_and_flags >> 16) as u16) & flag_bit) != 0
        };

        let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            collector.with_opaque_surface(|c| {
                assert!(c.in_opaque_surface_scope());
                let mut inside = WidgetOutput::default();
                inside.primitives.push(primitive::surface(
                    Rect::new(0.0, 0.0, 40.0, 20.0),
                    0.0,
                    Token::SURFACE,
                    10,
                ));
                c.push(10, inside);
                panic!("simulated failure inside SceneCollector opaque surface scope");
            });
        }));
        assert!(panic_res.is_err());
        assert!(!collector.in_opaque_surface_scope());

        let mut after = WidgetOutput::default();
        after.primitives.push(primitive::surface(
            Rect::new(0.0, 24.0, 40.0, 20.0),
            0.0,
            Token::SURFACE,
            11,
        ));
        collector.push(11, after);

        assert!(has_opaque_flag(&collector.primitives[0]));
        assert!(!has_opaque_flag(&collector.primitives[1]));
    }

    #[test]
    fn register_scroll_area_inherits_active_z_guard_and_portal_layer() {
        let mut collector = SceneCollector::new(1);
        let portal_base = unbound_abi::LayerTier::MODAL_STACK_BASE;
        collector.set_active_z_base(Some(portal_base));
        let area = ScrollableArea::vertical(
            0x9100_0001,
            Rect::new(10.0, 20.0, 200.0, 150.0),
            600.0,
            crate::ScrollPersistence::Ephemeral,
        );
        collector.register_scroll_area(area);
        collector.set_active_z_base(None);

        let registered = collector.take_scroll_areas();
        assert_eq!(registered.len(), 1);
        assert!(registered[0].layer.is_above_flow());
        assert_eq!(registered[0].z, portal_base);
    }

    fn make_glyph_prim(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        z: u16,
        kind: PrimType,
    ) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            local_pos: [x, y],
            size: [w, h],
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                kind,
                unbound_gpu::data::BlendMode::Normal,
                0,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            ..GpuPrimitiveInstance::default()
        }
    }

    #[test]
    fn redaction_strips_all_interaction_semantics_focus_and_scroll_i1() {
        let mut collector = SceneCollector::new(1);
        let rect = Rect::new(10.0, 10.0, 120.0, 32.0);
        let mut out = WidgetOutput::default();
        out.primitives
            .push(primitive::surface(rect, 4.0, Token::SURFACE, 5));
        out.hit = Some(HitRegion::ui(0x501, 5, rect));
        out.sub_hits.push(HitRegion::ui(0x502, 6, rect));
        out.a11y = Some(A11yNode::new(
            accesskit::Role::Button,
            "Submit".to_string(),
            rect,
        ));
        out.sub_a11y.push((
            0x503,
            A11yNode::new(accesskit::Role::Group, "Inner".to_string(), rect),
        ));
        out.focusable = true;
        out.focus_visual = Some(FocusVisualSpec::standard(rect, 4.0));
        out.focus_emits
            .push(FocusEmit::Node(FocusNode::new(FocusId::new(0x501))));
        out.scroll_areas.push(ScrollableArea::vertical(
            0x504,
            rect,
            400.0,
            crate::ScrollPersistence::Ephemeral,
        ));
        out.surfaces
            .push(SurfaceChrome::new(SurfaceRole::Card, rect, 5));
        out.overlays.push(OverlaySurface::new(
            0x505,
            crate::overlay::OverlayKind::Popover,
            rect,
        ));

        collector.with_redaction(RedactionMode::static_placeholder(), |c| {
            assert!(c.in_redaction_scope());
            c.push(0x501, out);
        });

        assert!(!collector.in_redaction_scope());
        assert!(collector.regions.is_empty());
        assert!(collector.hit_owners.is_empty());
        assert_eq!(collector.focus_tree().node_count(), 0);
        assert!(collector.take_scroll_areas().is_empty());
        assert!(collector.semantics.get(0x501).is_none());
        assert!(collector.semantics.get(0x503).is_none());
        assert!(collector.focus_adorner_spans.is_empty());
        assert!(collector.focusable_node_adorners.is_empty());
        assert!(collector.payloads.is_empty());
    }

    #[test]
    fn redaction_coalesces_same_line_glyphs_and_keeps_separate_lines() {
        let mut collector = SceneCollector::new(1);
        let mut out = WidgetOutput::default();
        out.primitives
            .push(make_glyph_prim(10.0, 20.0, 8.0, 14.0, 10, PrimType::Glyph));
        out.primitives
            .push(make_glyph_prim(19.0, 20.0, 9.0, 14.0, 10, PrimType::Glyph));
        out.primitives.push(make_glyph_prim(
            32.0,
            21.0,
            12.0,
            12.0,
            11,
            PrimType::GlyphColor,
        ));
        out.primitives
            .push(make_glyph_prim(10.0, 48.0, 8.0, 14.0, 10, PrimType::Glyph));
        out.primitives
            .push(make_glyph_prim(19.0, 48.0, 10.0, 14.0, 10, PrimType::Glyph));
        out.primitives
            .push(make_glyph_prim(10.0, 68.0, 100.0, 1.0, 12, PrimType::Line));
        out.primitives.push(make_glyph_prim(
            10.0,
            70.0,
            100.0,
            2.0,
            12,
            PrimType::Stroke,
        ));
        out.primitives.push(make_glyph_prim(
            10.0,
            74.0,
            100.0,
            8.0,
            12,
            PrimType::Shadow,
        ));

        collector.with_redaction(RedactionMode::static_placeholder(), |c| {
            c.push(0x601, out);
        });

        assert_eq!(collector.primitives.len(), 2);
        assert_eq!(collector.primitives[0].prim_type(), PrimType::RoundedRect);
        assert_eq!(collector.primitives[1].prim_type(), PrimType::RoundedRect);
        assert_eq!(collector.primitives[0].local_pos, [10.0, 20.0]);
        assert!((collector.primitives[0].size[0] - 34.0).abs() < 1e-3);
        assert_eq!(collector.primitives[1].local_pos, [10.0, 48.0]);
        assert!((collector.primitives[1].size[0] - 19.0).abs() < 1e-3);
        assert!(collector.payloads.is_empty());
    }

    #[test]
    fn redaction_projects_images_and_deferred_icons_to_skeleton_blocks() {
        let mut collector = SceneCollector::new(1);
        let mut out = WidgetOutput::default();
        out.primitives.push(GpuPrimitiveInstance {
            local_pos: [8.0, 8.0],
            size: [64.0, 48.0],
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Image,
                unbound_gpu::data::BlendMode::Normal,
                0,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(5, 1.0),
            ..GpuPrimitiveInstance::default()
        });
        out.icons.push(IconDrawCommand::centered(
            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Settings),
            Rect::new(80.0, 8.0, 24.0, 24.0),
            16.0,
            unbound_icons::IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(6),
        ));

        collector.with_redaction(RedactionMode::static_placeholder(), |c| {
            c.push(0x701, out);
        });

        assert_eq!(collector.primitives.len(), 2);
        for prim in &collector.primitives {
            assert_eq!(prim.prim_type(), PrimType::RoundedRect);
            assert_eq!(prim.fill_token_or_uv, u32::from(Token::SKELETON_BASE.raw()));
        }
        assert!(collector.payloads.is_empty());
    }

    #[test]
    fn redaction_shimmer_payload_respects_motion_policy_and_relocates_indices_i2() {
        let mut reduced_collector = SceneCollector::new(1);
        let mut out_reduced = WidgetOutput::default();
        out_reduced
            .primitives
            .push(make_glyph_prim(10.0, 10.0, 20.0, 12.0, 5, PrimType::Glyph));
        let reduced_mode =
            RedactionMode::from_motion_policy(unbound_anim::MotionPolicy::reduced(), Some(0.25));
        assert!(!reduced_mode.should_animate_shimmer());
        reduced_collector.with_redaction(reduced_mode, |c| {
            c.push(0x801, out_reduced);
        });
        assert_eq!(reduced_collector.primitives.len(), 1);
        assert!(reduced_collector.payloads.is_empty());
        assert_eq!(
            reduced_collector.primitives[0].fill_token_or_uv,
            u32::from(Token::SKELETON_BASE.raw())
        );

        let mut anim_collector = SceneCollector::new(1);
        let mut out1 = WidgetOutput::default();
        out1.primitives
            .push(make_glyph_prim(10.0, 10.0, 40.0, 12.0, 5, PrimType::Glyph));
        let mut out2 = WidgetOutput::default();
        out2.primitives
            .push(make_glyph_prim(10.0, 40.0, 60.0, 12.0, 5, PrimType::Glyph));
        let anim_mode =
            RedactionMode::from_motion_policy(unbound_anim::MotionPolicy::normal(), Some(0.35))
                .with_wave(Some(0.0), Some(400.0));
        assert!(anim_mode.should_animate_shimmer());
        anim_collector.with_redaction(anim_mode, |c| {
            c.push(0x802, out1);
            c.push(0x803, out2);
        });
        assert_eq!(anim_collector.primitives.len(), 2);
        assert_eq!(anim_collector.payloads.len(), 2);
        assert_eq!(anim_collector.primitives[0].extra_payload_idx, 0);
        assert_eq!(anim_collector.primitives[1].extra_payload_idx, 1);
        let (_, _, flags0) =
            GpuPrimitiveInstance::unpack_type(anim_collector.primitives[0].prim_type_and_flags);
        assert_ne!(
            flags0 & unbound_gpu::data::PrimFlags::GRADIENT_LINEAR.bits(),
            0
        );
    }

    #[test]
    fn redaction_neutralizes_control_fills_borders_and_suppresses_inner_glyphs() {
        let mut collector = SceneCollector::new(1);
        let mut out = WidgetOutput::default();
        out.primitives.push(primitive::surface(
            Rect::new(10.0, 10.0, 120.0, 32.0),
            4.0,
            Token::PRIMARY,
            10,
        ));
        let mut btn_glyph = make_glyph_prim(30.0, 18.0, 10.0, 14.0, 11, PrimType::Glyph);
        btn_glyph.clip_idx = unbound_gpu::data::CLIP_NONE;
        out.primitives.push(btn_glyph);

        let mut checkbox =
            primitive::surface(Rect::new(10.0, 56.0, 20.0, 20.0), 4.0, Token::NONE, 10);
        checkbox.border_width = f32_to_f16(1.5);
        checkbox.border_token_or_tex = u32::from(Token::CARD_BORDER.raw());
        out.primitives.push(checkbox);

        collector.with_redaction(RedactionMode::static_placeholder(), |c| {
            c.push(100, out);
        });
        assert_eq!(
            collector.primitives.len(),
            2,
            "button + checkbox should emit exactly 2 skeleton blocks (no inner button glyph overlay)"
        );
        for p in &collector.primitives {
            assert_eq!(p.fill_token_or_uv, u32::from(Token::SKELETON_BASE.raw()));
            assert_eq!(f16_to_f32(p.border_width), 0.0);
        }
    }

    #[test]
    fn redaction_coalesces_mixed_height_same_line_glyphs_into_level_bar() {
        let mut collector = SceneCollector::new(1);
        let mut out = WidgetOutput::default();
        let glyphs = [
            (10.0_f32, 10.0_f32, 8.0_f32, 14.0_f32),
            (20.0, 14.0, 7.0, 10.0),
            (29.0, 14.0, 7.0, 10.0),
            (38.0, 10.0, 6.0, 14.0),
            (52.0, 14.0, 8.0, 13.0),
        ];
        for (x, y, w, h) in glyphs {
            out.primitives
                .push(make_glyph_prim(x, y, w, h, 10, PrimType::Glyph));
        }
        collector.with_redaction(RedactionMode::static_placeholder(), |c| {
            c.push(101, out);
        });
        assert_eq!(
            collector.primitives.len(),
            1,
            "same-line mixed-height glyphs must coalesce into 1 level skeleton bar"
        );
        let p = &collector.primitives[0];
        assert!((p.local_pos[0] - 10.0).abs() < 0.01);
        assert!((p.size[0] - 50.0).abs() < 0.01);
        assert!((p.local_pos[1] - 10.0).abs() < 0.01);
        assert!((p.size[1] - 17.0).abs() < 0.01);
    }

    #[test]
    fn redaction_preserves_layout_panel_containers_and_their_inner_text() {
        let mut collector = SceneCollector::new(1);
        let mut out = WidgetOutput::default();
        out.primitives.push(primitive::surface(
            Rect::new(0.0, 0.0, 240.0, 400.0),
            0.0,
            Token::NAV_BG,
            5,
        ));
        out.primitives.push(primitive::surface(
            Rect::new(240.0, 0.0, 600.0, 36.0),
            0.0,
            Token::HEADER_BG,
            5,
        ));
        let mut nav_glyph = make_glyph_prim(20.0, 30.0, 10.0, 14.0, 10, PrimType::Glyph);
        nav_glyph.clip_idx = unbound_gpu::data::CLIP_NONE;
        out.primitives.push(nav_glyph);

        collector.with_redaction(RedactionMode::static_placeholder(), |c| {
            c.push(102, out);
        });
        assert_eq!(
            collector.primitives.len(),
            3,
            "layout panels must stay neutral containers and must not swallow inner text glyphs"
        );
        assert_eq!(
            collector.primitives[0].fill_token_or_uv,
            u32::from(Token::NAV_BG.raw())
        );
        assert_eq!(
            collector.primitives[1].fill_token_or_uv,
            u32::from(Token::HEADER_BG.raw())
        );
        assert_eq!(
            collector.primitives[2].fill_token_or_uv,
            u32::from(Token::SKELETON_BASE.raw())
        );
    }

    #[test]
    fn redaction_suppresses_icons_and_images_inside_redacted_controls() {
        let mut collector = SceneCollector::new(1);
        let mut out = WidgetOutput::default();
        out.primitives.push(primitive::surface(
            Rect::new(10.0, 10.0, 120.0, 32.0),
            4.0,
            Token::PRIMARY,
            10,
        ));
        let mut inner_icon = IconDrawCommand::centered(
            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Settings),
            Rect::new(20.0, 18.0, 16.0, 16.0),
            16.0,
            unbound_icons::IconRenderOptions::new(Token::ON_PRIMARY).with_z(11),
        );
        inner_icon.clip_idx = unbound_gpu::data::CLIP_NONE;
        out.icons.push(inner_icon);
        let mut outer_icon = IconDrawCommand::centered(
            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Settings),
            Rect::new(200.0, 18.0, 16.0, 16.0),
            16.0,
            unbound_icons::IconRenderOptions::new(Token::ON_SURFACE).with_z(11),
        );
        outer_icon.clip_idx = unbound_gpu::data::CLIP_NONE;
        out.icons.push(outer_icon);
        out.primitives.push(GpuPrimitiveInstance {
            local_pos: [44.0, 18.0],
            size: [16.0, 16.0],
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Image,
                unbound_gpu::data::BlendMode::Normal,
                0,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(11, 1.0),
            clip_idx: unbound_gpu::data::CLIP_NONE,
            ..GpuPrimitiveInstance::default()
        });

        collector.with_redaction(RedactionMode::static_placeholder(), |c| {
            c.push(103, out);
        });
        assert_eq!(
            collector.primitives.len(),
            2,
            "inner button icon/image must be suppressed while standalone icon remains projected"
        );
        assert!((collector.primitives[0].local_pos[0] - 10.0).abs() < 0.01);
        assert!((collector.primitives[1].local_pos[0] - 200.0).abs() < 0.01);
    }

    #[test]
    fn redaction_isolates_span_heights_across_wide_horizontal_gap() {
        let mut collector = SceneCollector::new(1);
        let mut out = WidgetOutput::default();
        out.primitives
            .push(make_glyph_prim(10.0, 10.0, 14.0, 24.0, 10, PrimType::Glyph));
        out.primitives
            .push(make_glyph_prim(26.0, 12.0, 12.0, 22.0, 10, PrimType::Glyph));
        out.primitives
            .push(make_glyph_prim(240.0, 16.0, 8.0, 12.0, 10, PrimType::Glyph));
        out.primitives
            .push(make_glyph_prim(250.0, 16.0, 8.0, 12.0, 10, PrimType::Glyph));

        collector.with_redaction(RedactionMode::static_placeholder(), |c| {
            c.push(104, out);
        });
        assert_eq!(collector.primitives.len(), 2);
        let left = &collector.primitives[0];
        let right = &collector.primitives[1];
        assert!(
            (left.size[1] - 24.0).abs() < 0.01,
            "left title span should keep 24px height"
        );
        assert!(
            (right.size[1] - 12.0).abs() < 0.01,
            "right caption span must keep 12px height instead of stretching to 24px"
        );
    }

    #[test]
    fn redaction_scope_restores_stack_on_panic() {
        let mut collector = SceneCollector::new(1);
        assert!(!collector.in_redaction_scope());
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            collector.with_redaction(RedactionMode::static_placeholder(), |c| {
                assert!(c.in_redaction_scope());
                panic!("simulated unwind inside redaction scope");
            });
        }));
        assert!(res.is_err());
        assert!(!collector.in_redaction_scope());
    }

    #[test]
    fn focus_contract_suppresses_decorative_and_synthesizes_leaf_activation() {
        let mut collector = SceneCollector::new(1);
        let mut deco = WidgetOutput {
            focusable: true,
            ..Default::default()
        };
        deco = deco.with_focus_contract(crate::ergonomics::FocusContract::Decorative);
        collector.push(101, deco);
        assert!(
            collector.focus_tree.node(FocusId::new(101)).is_none(),
            "Decorative contract must suppress fallback FocusNode even when focusable=true"
        );

        let mut leaf = WidgetOutput {
            focusable: true,
            ..Default::default()
        };
        leaf = leaf.with_focus_contract(crate::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Toggle,
        });
        collector.push(102, leaf);
        let node = collector
            .focus_tree
            .node(FocusId::new(102))
            .expect("LeafAction contract should synthesize FocusNode");
        assert_eq!(node.activation, unbound_input::ActivationPolicy::Toggle);
    }
}
