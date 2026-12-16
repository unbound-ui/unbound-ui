//! Element subtree primitive snapshot capture, K=3 multi-selection stacking,
//! and 420x320dp safe envelope composition with right/bottom feathering.

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_gpu::{
    BlendMode, CLIP_NONE, Camera, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform,
    PassLayer, PrimFlags, PrimType, SceneUpload, SnapshotFeather, SubElement,
    TRANSFORM_ANIMATED_BIT,
};
use unbound_math::{Affine2, Rect, Vec2, f32_to_f16};
use unbound_theme::Token;

use unbound_gpu::data::TRANSFORM_INDEX_MASK;

use crate::{SceneCollector, WidgetOutput};

/// Default safe envelope size (`420x320dp`) for offscreen drag snapshots.
pub const DEFAULT_SNAPSHOT_ENVELOPE_SIZE: [f32; 2] = [420.0, 320.0];

/// Default maximum number of sampled elements in a multi-selection stack (`K = 3`).
pub const DEFAULT_MAX_MULTI_SELECT_SAMPLES: usize = 3;

/// Default right/bottom transparent feathering width in logical dp when exceeding the envelope.
pub const DEFAULT_FEATHER_EXTENT_DP: f32 = 32.0;

/// Self-contained primitive snapshot of an element and its subtree, normalized to `(0, 0)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementPrimitiveSnapshot {
    /// Captured primitives normalized so `source_bounds` top-left maps to `(0, 0)`.
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// Remapped transforms (`transforms[0]` is `IDENTITY` when non-empty).
    pub transforms: Vec<GpuTransform>,
    /// Remapped internal clip nodes (ancestor scroll/viewport clips stripped).
    pub clips: Vec<GpuClipNode>,
    /// Remapped payloads referenced by `primitives`.
    pub payloads: Vec<GpuPayload>,
    /// Unclipped logical size `[width, height]` in dp.
    pub size: Vec2,
    /// Original screen-space bounding box before normalization to `(0, 0)`.
    pub source_bounds: Rect,
    /// Root element key that initiated the capture.
    pub root_key: u64,
}

impl ElementPrimitiveSnapshot {
    /// Returns `true` if no primitives were captured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.primitives.is_empty()
    }

    /// Builds a [`Camera`] sized to this snapshot at `dpi_scale`.
    #[must_use]
    pub fn camera(&self, dpi_scale: f32) -> Camera {
        Camera::ui(
            (self.size.x.max(1.0), self.size.y.max(1.0)),
            dpi_scale.clamp(0.5, 4.0),
        )
    }

    /// Borrows this snapshot as a [`SceneUpload`] ready for offscreen rasterization.
    #[must_use]
    pub fn to_scene_upload(&self, generation: u64, dpi_scale: f32) -> SceneUpload<'_> {
        SceneUpload {
            primitives: &self.primitives,
            transforms: &self.transforms,
            clips: &self.clips,
            payloads: &self.payloads,
            generation,
            camera: self.camera(dpi_scale),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        }
    }
}

/// Visual transform and opacity parameters for one layer in a multi-selection stack.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DragSnapshotLayerStyle {
    /// Offset in logical dp relative to the primary layer.
    pub offset: [f32; 2],
    /// Rotation angle in radians around the layer's center.
    pub angle_rad: f32,
    /// Opacity multiplier in `0.0..=1.0`.
    pub opacity: f32,
}

/// Configuration for [`compose_drag_snapshot`].
#[derive(Clone, Debug, PartialEq)]
pub struct DragSnapshotCompositeConfig {
    /// Maximum safe envelope `[width, height]` in dp before 1:1 feathered cropping kicks in.
    pub envelope_size: [f32; 2],
    /// Feathering fade-out width/height in dp along right/bottom edges when clipped.
    pub feather_extent_dp: f32,
    /// Maximum total layers in the stack (`K = 3` by default: 1 primary + up to 2 secondaries).
    pub max_samples: usize,
    /// Fill token for synthesized off-viewport congruent rounded theme backplates.
    pub backplate_fill: Token,
    /// Border token for synthesized off-viewport congruent rounded theme backplates.
    pub backplate_border: Token,
    /// Border width in dp for synthesized backplates.
    pub backplate_border_width: f32,
    /// Per-layer offset, tilt, and opacity for `[primary, secondary_1, secondary_2]`.
    pub layer_styles: [DragSnapshotLayerStyle; 3],
}

impl Default for DragSnapshotCompositeConfig {
    fn default() -> Self {
        Self {
            envelope_size: DEFAULT_SNAPSHOT_ENVELOPE_SIZE,
            feather_extent_dp: DEFAULT_FEATHER_EXTENT_DP,
            max_samples: DEFAULT_MAX_MULTI_SELECT_SAMPLES,
            backplate_fill: Token::SURFACE_RAISED,
            backplate_border: Token::OUTLINE,
            backplate_border_width: 1.0,
            layer_styles: [
                DragSnapshotLayerStyle {
                    offset: [0.0, 0.0],
                    angle_rad: 0.0,
                    opacity: 1.0,
                },
                DragSnapshotLayerStyle {
                    offset: [8.0, 6.0],
                    angle_rad: 0.045,
                    opacity: 0.85,
                },
                DragSnapshotLayerStyle {
                    offset: [16.0, 12.0],
                    angle_rad: -0.045,
                    opacity: 0.70,
                },
            ],
        }
    }
}

/// Composed drag snapshot ready for offscreen rasterization or direct replay.
#[derive(Clone, Debug, PartialEq)]
pub struct DragSnapshotComposite {
    /// Ordered primitives from backmost layer to frontmost primary layer.
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// Remapped transforms (`transforms[0]` is `IDENTITY`).
    pub transforms: Vec<GpuTransform>,
    /// Remapped clips normalized to the composite's `(0, 0)` origin.
    pub clips: Vec<GpuClipNode>,
    /// Remapped payloads.
    pub payloads: Vec<GpuPayload>,
    /// Full 1:1 unclipped composite size `[width, height]` in dp.
    pub content_size: Vec2,
    /// Clamped safe envelope size `[width, height]` in dp (e.g. `<= 420x320dp`).
    pub envelope_size: Vec2,
    /// Right/bottom alpha feathering bands when `content_size` exceeds `envelope_size`.
    pub feather: SnapshotFeather,
    /// Number of real visible elements sampled (`1..=3`).
    pub sampled_count: usize,
    /// Number of off-viewport congruent rounded theme backplates synthesized.
    pub synthesized_backplate_count: usize,
}

impl DragSnapshotComposite {
    /// Borrows this composite as a [`SceneUpload`] sized to `envelope_size` at 1:1 scale.
    #[must_use]
    pub fn to_scene_upload(&self, generation: u64, dpi_scale: f32) -> SceneUpload<'_> {
        SceneUpload {
            primitives: &self.primitives,
            transforms: &self.transforms,
            clips: &self.clips,
            payloads: &self.payloads,
            generation,
            camera: Camera::ui(
                (self.envelope_size.x.max(1.0), self.envelope_size.y.max(1.0)),
                dpi_scale.clamp(0.5, 4.0),
            ),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        }
    }
}

fn is_noop_rounded_clip(slot: [f32; 4]) -> bool {
    !unbound_gpu::is_finite_rounded_clip(slot)
}

fn relax_and_normalize_clip(
    mut clip: GpuClipNode,
    outer_clip: Option<&GpuClipNode>,
    source_bounds: Rect,
    origin: Vec2,
) -> GpuClipNode {
    if let Some(outer) = outer_clip {
        let eps = 1.0e-3;
        if (clip.aabb_clip[0] - outer.aabb_clip[0]).abs() < eps
            && source_bounds.origin.x < outer.aabb_clip[0]
        {
            clip.aabb_clip[0] = source_bounds.origin.x;
        }
        if (clip.aabb_clip[1] - outer.aabb_clip[1]).abs() < eps
            && source_bounds.origin.y < outer.aabb_clip[1]
        {
            clip.aabb_clip[1] = source_bounds.origin.y;
        }
        if (clip.aabb_clip[2] - outer.aabb_clip[2]).abs() < eps
            && source_bounds.max().x > outer.aabb_clip[2]
        {
            clip.aabb_clip[2] = source_bounds.max().x;
        }
        if (clip.aabb_clip[3] - outer.aabb_clip[3]).abs() < eps
            && source_bounds.max().y > outer.aabb_clip[3]
        {
            clip.aabb_clip[3] = source_bounds.max().y;
        }

        let clear_if_inherited = |slot: &mut [f32; 4], radii: &mut [u16; 4], cn: &mut f32| {
            let matches_outer_0 = !is_noop_rounded_clip(outer.rounded_clip_0)
                && *slot == outer.rounded_clip_0
                && *radii == outer.radii_0;
            let matches_outer_1 = !is_noop_rounded_clip(outer.rounded_clip_1)
                && *slot == outer.rounded_clip_1
                && *radii == outer.radii_1;
            if matches_outer_0 || matches_outer_1 {
                *slot = unbound_gpu::NOOP_ROUNDED_CLIP;
                *radii = [0; 4];
                *cn = unbound_math::CORNER_N_ROUND;
            }
        };
        clear_if_inherited(
            &mut clip.rounded_clip_0,
            &mut clip.radii_0,
            &mut clip.corner_n[0],
        );
        clear_if_inherited(
            &mut clip.rounded_clip_1,
            &mut clip.radii_1,
            &mut clip.corner_n[1],
        );
    }

    clip.aabb_clip[0] -= origin.x;
    clip.aabb_clip[2] -= origin.x;
    clip.aabb_clip[1] -= origin.y;
    clip.aabb_clip[3] -= origin.y;
    if !is_noop_rounded_clip(clip.rounded_clip_0) {
        clip.rounded_clip_0[0] -= origin.x;
        clip.rounded_clip_0[1] -= origin.y;
    }
    if !is_noop_rounded_clip(clip.rounded_clip_1) {
        clip.rounded_clip_1[0] -= origin.x;
        clip.rounded_clip_1[1] -= origin.y;
    }
    clip
}

fn transform_clip_by_affine(mut clip: GpuClipNode, affine: &Affine2) -> GpuClipNode {
    let aabb_rect = Rect::new(
        clip.aabb_clip[0],
        clip.aabb_clip[1],
        (clip.aabb_clip[2] - clip.aabb_clip[0]).max(0.0),
        (clip.aabb_clip[3] - clip.aabb_clip[1]).max(0.0),
    );
    let transformed_aabb = affine.transform_rect_bounds(&aabb_rect);
    clip.aabb_clip = [
        transformed_aabb.origin.x,
        transformed_aabb.origin.y,
        transformed_aabb.max().x,
        transformed_aabb.max().y,
    ];
    if !is_noop_rounded_clip(clip.rounded_clip_0) {
        let c = Vec2::new(
            affine.m00 * clip.rounded_clip_0[0] + affine.m01 * clip.rounded_clip_0[1] + affine.tx,
            affine.m10 * clip.rounded_clip_0[0] + affine.m11 * clip.rounded_clip_0[1] + affine.ty,
        );
        clip.rounded_clip_0[0] = c.x;
        clip.rounded_clip_0[1] = c.y;
    }
    if !is_noop_rounded_clip(clip.rounded_clip_1) {
        let c = Vec2::new(
            affine.m00 * clip.rounded_clip_1[0] + affine.m01 * clip.rounded_clip_1[1] + affine.tx,
            affine.m10 * clip.rounded_clip_1[0] + affine.m11 * clip.rounded_clip_1[1] + affine.ty,
        );
        clip.rounded_clip_1[0] = c.x;
        clip.rounded_clip_1[1] = c.y;
    }
    clip
}

impl SceneCollector {
    /// Extracts a normalized [`ElementPrimitiveSnapshot`] for `root_key` and its `subtree_keys`.
    ///
    /// Preserves draw order across [`Self::node_spans`], normalizes all coordinates to `(0, 0)`,
    /// remaps transforms, clips, and payloads, and strips ancestor scroll/viewport clipping.
    #[must_use]
    pub fn extract_subtree_snapshot(
        &self,
        root_key: u64,
        subtree_keys: &[u64],
    ) -> Option<ElementPrimitiveSnapshot> {
        let mut seen_spans = FxHashSet::default();
        let mut spans: Vec<(u32, u32)> = Vec::new();
        for &k in subtree_keys {
            if let Some(&(start, end)) = self.node_spans.get(&k)
                && start < end
                && seen_spans.insert((start, end))
            {
                spans.push((start, end));
            }
        }
        if spans.is_empty() {
            return None;
        }
        spans.sort_unstable_by_key(|&(start, _)| start);

        let mut raw_prims = Vec::new();
        for &(start, end) in &spans {
            let s = usize::try_from(start).ok()?;
            let e = usize::try_from(end).ok()?;
            if let Some(slice) = self.primitives.get(s..e) {
                raw_prims.extend_from_slice(slice);
            }
        }
        if raw_prims.is_empty() {
            return None;
        }

        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for prim in &raw_prims {
            let mut r = Rect::new(
                prim.local_pos[0],
                prim.local_pos[1],
                prim.size[0].max(0.0),
                prim.size[1].max(0.0),
            );
            let tf_idx = prim.transform_index();
            if tf_idx != 0
                && let Some(tf) = self.transforms.get(tf_idx as usize)
            {
                r = tf.to_affine().transform_rect_bounds(&r);
            }
            min_x = min_x.min(r.origin.x);
            min_y = min_y.min(r.origin.y);
            max_x = max_x.max(r.max().x);
            max_y = max_y.max(r.max().y);
        }
        if !min_x.is_finite() || !min_y.is_finite() {
            return None;
        }
        let source_bounds = Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        );
        let origin = Vec2::new(source_bounds.origin.x, source_bounds.origin.y);

        // Identify ancestor scroll/outer clips to strip.
        let mut ancestor_clips = FxHashSet::default();
        for area in &self.scroll_areas {
            if area.clip_idx != CLIP_NONE {
                ancestor_clips.insert(area.clip_idx);
            }
        }
        let outer_clip_idx = self
            .node_spans
            .get(&root_key)
            .copied()
            .filter(|&(start, end)| start < end)
            .or_else(|| spans.first().copied())
            .and_then(|(start, end)| {
                if start < end {
                    self.primitives
                        .get(start as usize)
                        .map(|p| p.clip_idx)
                        .filter(|&c| c != CLIP_NONE)
                } else {
                    None
                }
            });
        if let Some(outer_idx) = outer_clip_idx {
            ancestor_clips.insert(outer_idx);
        }
        let outer_clip_node = outer_clip_idx.and_then(|idx| self.clips.get(idx as usize));

        let mut out_transforms = vec![GpuTransform::IDENTITY];
        let mut tf_remap: FxHashMap<u32, u32> = FxHashMap::default();
        let mut out_clips = Vec::new();
        let mut clip_remap: FxHashMap<u32, u32> = FxHashMap::default();
        let mut out_payloads = Vec::new();
        let mut payload_remap: FxHashMap<u32, u32> = FxHashMap::default();

        for prim in &mut raw_prims {
            let raw_tf_idx = prim.transform_index();
            if raw_tf_idx == 0 {
                prim.local_pos[0] -= origin.x;
                prim.local_pos[1] -= origin.y;
            } else if let Some(&mapped) = tf_remap.get(&raw_tf_idx) {
                let anim_bit = prim.transform_idx & TRANSFORM_ANIMATED_BIT;
                prim.transform_idx = anim_bit | mapped;
            } else if let Some(src_tf) = self.transforms.get(raw_tf_idx as usize) {
                let mut tf = *src_tf;
                tf.translation[0] -= origin.x;
                tf.translation[1] -= origin.y;
                let mapped = u32::try_from(out_transforms.len()).unwrap_or(TRANSFORM_INDEX_MASK)
                    & TRANSFORM_INDEX_MASK;
                out_transforms.push(tf);
                tf_remap.insert(raw_tf_idx, mapped);
                let anim_bit = prim.transform_idx & TRANSFORM_ANIMATED_BIT;
                prim.transform_idx = anim_bit | mapped;
            } else {
                prim.transform_idx = 0;
                prim.local_pos[0] -= origin.x;
                prim.local_pos[1] -= origin.y;
            }

            if prim.clip_idx != CLIP_NONE {
                if ancestor_clips.contains(&prim.clip_idx) {
                    prim.clip_idx = CLIP_NONE;
                } else if let Some(&mapped_clip) = clip_remap.get(&prim.clip_idx) {
                    prim.clip_idx = mapped_clip;
                } else if let Some(&src_clip) = self.clips.get(prim.clip_idx as usize) {
                    let normalized =
                        relax_and_normalize_clip(src_clip, outer_clip_node, source_bounds, origin);
                    let mapped_clip = u32::try_from(out_clips.len()).unwrap_or(CLIP_NONE - 1);
                    out_clips.push(normalized);
                    clip_remap.insert(prim.clip_idx, mapped_clip);
                    prim.clip_idx = mapped_clip;
                } else {
                    prim.clip_idx = CLIP_NONE;
                }
            }

            if WidgetOutput::primitive_uses_payload(prim) {
                let src_idx = prim.extra_payload_idx;
                if let Some(&mapped_pl) = payload_remap.get(&src_idx) {
                    prim.extra_payload_idx = mapped_pl;
                } else if let Some(&src_pl) = self.payloads.get(src_idx as usize) {
                    let mapped_pl = u32::try_from(out_payloads.len()).unwrap_or(u32::MAX);
                    out_payloads.push(src_pl);
                    payload_remap.insert(src_idx, mapped_pl);
                    prim.extra_payload_idx = mapped_pl;
                }
            }
        }

        Some(ElementPrimitiveSnapshot {
            primitives: raw_prims,
            transforms: out_transforms,
            clips: out_clips,
            payloads: out_payloads,
            size: Vec2::new(source_bounds.width(), source_bounds.height()),
            source_bounds,
            root_key,
        })
    }
}

fn extract_primary_corner_radii(primary: &ElementPrimitiveSnapshot) -> [u16; 4] {
    for prim in &primary.primitives {
        if prim.prim_type() == PrimType::RoundedRect && prim.corner_radii != [0; 4] {
            return prim.corner_radii;
        }
    }
    [f32_to_f16(8.0); 4]
}

fn synthesize_backplate_snapshot(
    primary: &ElementPrimitiveSnapshot,
    config: &DragSnapshotCompositeConfig,
) -> ElementPrimitiveSnapshot {
    let size = Vec2::new(primary.size.x.max(16.0), primary.size.y.max(16.0));
    let corner_radii = extract_primary_corner_radii(primary);
    let flags = PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits();
    let prim = GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [0.0, 0.0],
        size: [size.x, size.y],
        corner_radii,
        border_width: f32_to_f16(config.backplate_border_width),
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(config.backplate_fill.raw()),
        border_token_or_tex: u32::from(config.backplate_border.raw()),
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            flags,
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
        extra_payload_idx: 0,
    };
    ElementPrimitiveSnapshot {
        primitives: vec![prim],
        transforms: vec![GpuTransform::IDENTITY],
        clips: Vec::new(),
        payloads: Vec::new(),
        size,
        source_bounds: Rect::new(0.0, 0.0, size.x, size.y),
        root_key: 0,
    }
}

/// Composes a `K = 3` multi-selection drag stack (primary + up to 2 visible secondaries
/// with offset/tilt/opacity, plus congruent rounded theme backplates for off-viewport items)
/// and applies the `420x320dp` safe envelope with 1:1 scale and right/bottom alpha feathering.
#[must_use]
pub fn compose_drag_snapshot(
    primary: &ElementPrimitiveSnapshot,
    secondaries: &[ElementPrimitiveSnapshot],
    total_selected: usize,
    config: &DragSnapshotCompositeConfig,
) -> DragSnapshotComposite {
    let max_samples = config.max_samples.clamp(1, 3);
    let target_layers = total_selected.max(1).min(max_samples);

    let mut layers: Vec<(usize, ElementPrimitiveSnapshot, bool)> =
        Vec::with_capacity(target_layers);
    layers.push((0, primary.clone(), false));

    let mut sampled_count = 1usize;
    let mut synthesized_backplate_count = 0usize;

    for sec in secondaries.iter().take(target_layers - 1) {
        if !sec.is_empty() {
            let slot_idx = layers.len();
            layers.push((slot_idx, sec.clone(), false));
            sampled_count += 1;
        }
    }

    while layers.len() < target_layers {
        let slot_idx = layers.len();
        layers.push((
            slot_idx,
            synthesize_backplate_snapshot(primary, config),
            true,
        ));
        synthesized_backplate_count += 1;
    }

    // Compute affine per layer and overall bounding box before normalizing to (0, 0).
    let mut layer_affines: Vec<(
        usize,
        Affine2,
        DragSnapshotLayerStyle,
        &ElementPrimitiveSnapshot,
    )> = Vec::with_capacity(layers.len());
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for (slot_idx, snap, _) in &layers {
        let style = config.layer_styles[*slot_idx];
        let cx = snap.size.x * 0.5;
        let cy = snap.size.y * 0.5;
        let affine = if style.angle_rad.abs() > 1.0e-5 {
            Affine2::translation(Vec2::new(-cx, -cy))
                .then(&Affine2::rotation(style.angle_rad))
                .then(&Affine2::translation(Vec2::new(
                    cx + style.offset[0],
                    cy + style.offset[1],
                )))
        } else {
            Affine2::translation(Vec2::new(style.offset[0], style.offset[1]))
        };

        for prim in &snap.primitives {
            let base_rect = Rect::new(
                prim.local_pos[0],
                prim.local_pos[1],
                prim.size[0].max(0.0),
                prim.size[1].max(0.0),
            );
            let tf_idx = prim.transform_index();
            let prim_affine = if tf_idx != 0
                && let Some(tf) = snap.transforms.get(tf_idx as usize)
            {
                tf.to_affine().then(&affine)
            } else {
                affine
            };
            let bounds = prim_affine.transform_rect_bounds(&base_rect);
            min_x = min_x.min(bounds.origin.x);
            min_y = min_y.min(bounds.origin.y);
            max_x = max_x.max(bounds.max().x);
            max_y = max_y.max(bounds.max().y);
        }
        layer_affines.push((*slot_idx, affine, style, snap));
    }

    if !min_x.is_finite() || !min_y.is_finite() {
        min_x = 0.0;
        min_y = 0.0;
        max_x = primary.size.x.max(1.0);
        max_y = primary.size.y.max(1.0);
    }
    let shift = Vec2::new(-min_x, -min_y);
    let content_size = Vec2::new((max_x - min_x).max(1.0), (max_y - min_y).max(1.0));

    let mut out_primitives = Vec::new();
    let mut out_transforms = vec![GpuTransform::IDENTITY];
    let mut out_clips = Vec::new();
    let mut out_payloads = Vec::new();

    // Emit from backmost (highest slot_idx) to frontmost (slot_idx = 0) with monotonic Z bands.
    let layer_count = layer_affines.len();
    let band_size: u32 = 65535 / u32::try_from(layer_count.max(1)).unwrap_or(1);

    for (order_idx, (_, layer_affine, style, snap)) in layer_affines.iter().rev().enumerate() {
        let shifted_affine = layer_affine.then(&Affine2::translation(shift));
        let is_identity_shift = shifted_affine == Affine2::IDENTITY;

        let z_base = u32::try_from(order_idx).unwrap_or(0) * band_size;
        let z_top = if order_idx + 1 == layer_count {
            65535u32
        } else {
            z_base + band_size.saturating_sub(1)
        };

        let clip_base = u32::try_from(out_clips.len()).unwrap_or(CLIP_NONE - 1);
        for &clip in &snap.clips {
            out_clips.push(transform_clip_by_affine(clip, &shifted_affine));
        }

        let payload_base = u32::try_from(out_payloads.len()).unwrap_or(u32::MAX);
        out_payloads.extend_from_slice(&snap.payloads);

        // Allocate a layer transform if `shifted_affine` is non-identity.
        let layer_tf_idx = if is_identity_shift {
            0
        } else {
            let idx = u32::try_from(out_transforms.len()).unwrap_or(TRANSFORM_INDEX_MASK)
                & TRANSFORM_INDEX_MASK;
            out_transforms.push(GpuTransform::from_affine(shifted_affine));
            idx
        };

        let mut tf_remap: FxHashMap<u32, u32> = FxHashMap::default();
        for src_prim in &snap.primitives {
            let mut prim = *src_prim;
            let raw_tf = prim.transform_index();
            if raw_tf == 0 {
                prim.transform_idx = (prim.transform_idx & TRANSFORM_ANIMATED_BIT) | layer_tf_idx;
            } else if let Some(&mapped) = tf_remap.get(&raw_tf) {
                prim.transform_idx = (prim.transform_idx & TRANSFORM_ANIMATED_BIT) | mapped;
            } else if let Some(src_tf) = snap.transforms.get(raw_tf as usize) {
                let composed = src_tf.to_affine().then(&shifted_affine);
                let mapped = u32::try_from(out_transforms.len()).unwrap_or(TRANSFORM_INDEX_MASK)
                    & TRANSFORM_INDEX_MASK;
                out_transforms.push(GpuTransform::from_affine(composed));
                tf_remap.insert(raw_tf, mapped);
                prim.transform_idx = (prim.transform_idx & TRANSFORM_ANIMATED_BIT) | mapped;
            }

            if prim.clip_idx != CLIP_NONE {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
            }
            if WidgetOutput::primitive_uses_payload(&prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }

            let src_z = prim.z_and_opacity >> 16;
            let mapped_z = z_base + ((src_z * (z_top - z_base)) / 65535);
            let src_alpha = f32::from((prim.z_and_opacity & 0xFFFF) as u16) / 65535.0;
            let combined_alpha = (src_alpha * style.opacity).clamp(0.0, 1.0);
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                u16::try_from(mapped_z.min(65535)).unwrap_or(65535),
                combined_alpha,
            );
            out_primitives.push(prim);
        }
    }

    let max_w = config.envelope_size[0].max(1.0);
    let max_h = config.envelope_size[1].max(1.0);
    let env_w = content_size.x.min(max_w);
    let env_h = content_size.y.min(max_h);
    let envelope_size = Vec2::new(env_w, env_h);

    let feather_dp = config.feather_extent_dp.max(0.0);
    let feather = SnapshotFeather {
        right_dp: if content_size.x > max_w + 0.5 {
            feather_dp.min(env_w * 0.25)
        } else {
            0.0
        },
        bottom_dp: if content_size.y > max_h + 0.5 {
            feather_dp.min(env_h * 0.25)
        } else {
            0.0
        },
    };

    DragSnapshotComposite {
        primitives: out_primitives,
        transforms: out_transforms,
        clips: out_clips,
        payloads: out_payloads,
        content_size,
        envelope_size,
        feather,
        sampled_count,
        synthesized_backplate_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ScrollPersistence, ScrollableArea, WidgetOutput};
    use unbound_gpu::data::GpuPayload;

    fn solid_rect_prim(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        z: u16,
    ) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w, h],
            corner_radii: [f32_to_f16(radius); 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: u32::from(Token::SURFACE_RAISED.raw()),
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            extra_payload_idx: 0,
        }
    }

    #[test]
    fn extract_subtree_snapshot_normalizes_to_origin_and_strips_ancestor_scroll_clip() {
        let mut collector = SceneCollector::new(1);

        // Outer scroll viewport clips at y = [100, 300], with rounded corners.
        let scroll_viewport = Rect::new(0.0, 100.0, 800.0, 200.0);
        let mut scroll_clip = GpuClipNode::from_aabb(scroll_viewport.to_min_max_array());
        scroll_clip.rounded_clip_0 = scroll_viewport.to_center_half();
        scroll_clip.radii_0 = [f32_to_f16(12.0); 4];
        let scroll_clip_idx = collector.push_clip(scroll_clip, scroll_viewport);
        let mut area =
            ScrollableArea::vertical(99, scroll_viewport, 1000.0, ScrollPersistence::Ephemeral);
        area.clip_idx = scroll_clip_idx;
        collector.scroll_areas.push(area);

        // Root card (key = 10) at (120, 220), size (180, 200) -> extends below scroll_viewport (420 > 300).
        let mut card_out = WidgetOutput::default();
        card_out
            .primitives
            .push(solid_rect_prim(120.0, 220.0, 180.0, 200.0, 8.0, 1000));
        collector.push(10, card_out);

        // Card internal rounded clip for thumbnail/text children.
        let card_rect = Rect::new(120.0, 220.0, 180.0, 200.0);
        let mut card_clip = GpuClipNode::from_aabb(card_rect.to_min_max_array());
        card_clip.rounded_clip_0 = card_rect.to_center_half();
        card_clip.radii_0 = [f32_to_f16(8.0); 4];
        collector.push_clip(card_clip, card_rect);

        // Child 1 (key = 11): thumbnail at (130, 230) with payload.
        let mut thumb_out = WidgetOutput::default();
        let mut thumb = solid_rect_prim(130.0, 230.0, 160.0, 100.0, 4.0, 1010);
        thumb.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::Image,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
        );
        thumb.extra_payload_idx = 0;
        thumb_out.primitives.push(thumb);
        thumb_out.payloads.push(GpuPayload::gradient_linear(
            [0.0, 0.0],
            [1.0, 1.0],
            1,
            2,
            1.0,
        ));
        collector.push(11, thumb_out);

        // Child 2 (key = 12): label below scroll cutoff at y = 350..380.
        let mut label_out = WidgetOutput::default();
        label_out
            .primitives
            .push(solid_rect_prim(130.0, 350.0, 160.0, 30.0, 0.0, 1020));
        collector.push(12, label_out);

        collector.pop_clip();
        collector.pop_clip();

        let snap = collector
            .extract_subtree_snapshot(10, &[10, 11, 12])
            .expect("snapshot");

        assert_eq!(snap.primitives.len(), 3);
        assert_eq!(snap.source_bounds, Rect::new(120.0, 220.0, 180.0, 200.0));
        assert_eq!(snap.size, Vec2::new(180.0, 200.0));

        // Root primitive normalized to (0, 0) and ancestor scroll clip stripped.
        assert_eq!(snap.primitives[0].local_pos, [0.0, 0.0]);
        assert_eq!(snap.primitives[0].clip_idx, CLIP_NONE);

        // Child primitives normalized relative to (120, 220).
        assert_eq!(snap.primitives[1].local_pos, [10.0, 10.0]);
        assert_eq!(snap.primitives[1].extra_payload_idx, 0);
        assert_eq!(snap.payloads.len(), 1);
        assert_eq!(snap.primitives[2].local_pos, [10.0, 130.0]);

        // Internal rounded clip relaxed to full card height (200dp) and normalized to (0, 0).
        assert_ne!(snap.primitives[1].clip_idx, CLIP_NONE);
        let internal_clip = snap.clips[snap.primitives[1].clip_idx as usize];
        assert_eq!(internal_clip.aabb_clip, [0.0, 0.0, 180.0, 200.0]);
    }

    #[test]
    fn compose_drag_snapshot_k3_stacks_visible_and_synthesizes_offscreen_backplates() {
        let primary = ElementPrimitiveSnapshot {
            primitives: vec![solid_rect_prim(0.0, 0.0, 120.0, 140.0, 10.0, 1000)],
            transforms: vec![GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            size: Vec2::new(120.0, 140.0),
            source_bounds: Rect::new(10.0, 20.0, 120.0, 140.0),
            root_key: 1,
        };
        let sec1 = ElementPrimitiveSnapshot {
            root_key: 2,
            ..primary.clone()
        };

        // 5 selected items, but only 1 secondary is visible -> 1 sampled secondary + 1 synthesized backplate (K = 3).
        let comp = compose_drag_snapshot(
            &primary,
            &[sec1],
            5,
            &DragSnapshotCompositeConfig::default(),
        );

        assert_eq!(comp.sampled_count, 2);
        assert_eq!(comp.synthesized_backplate_count, 1);
        assert_eq!(comp.primitives.len(), 3);
        assert!(comp.transforms.len() >= 3);
        // Backmost layer (synthesized backplate) has lowest z, frontmost (primary) has highest z.
        let z_back = comp.primitives[0].z_and_opacity >> 16;
        let z_mid = comp.primitives[1].z_and_opacity >> 16;
        let z_front = comp.primitives[2].z_and_opacity >> 16;
        assert!(z_back < z_mid && z_mid < z_front);
        // Synthesized backplate copies primary's 10dp corner radii.
        assert_eq!(comp.primitives[0].corner_radii, [f32_to_f16(10.0); 4]);
        // Fits within 420x320dp -> no feathering needed.
        assert!(comp.feather.is_empty());
        assert_eq!(comp.envelope_size, comp.content_size);
    }

    #[test]
    fn compose_drag_snapshot_clamps_to_420x320_envelope_at_1_to_1_with_right_bottom_feather() {
        let oversized = ElementPrimitiveSnapshot {
            primitives: vec![solid_rect_prim(0.0, 0.0, 600.0, 400.0, 8.0, 1000)],
            transforms: vec![GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            size: Vec2::new(600.0, 400.0),
            source_bounds: Rect::new(0.0, 0.0, 600.0, 400.0),
            root_key: 1,
        };

        let comp =
            compose_drag_snapshot(&oversized, &[], 1, &DragSnapshotCompositeConfig::default());

        assert_eq!(comp.content_size, Vec2::new(600.0, 400.0));
        assert_eq!(comp.envelope_size, Vec2::new(420.0, 320.0));
        // Primitive keeps 1:1 scale (600x400), not shrunk down.
        assert_eq!(comp.primitives[0].size, [600.0, 400.0]);
        assert_eq!(comp.feather.right_dp, DEFAULT_FEATHER_EXTENT_DP);
        assert_eq!(comp.feather.bottom_dp, DEFAULT_FEATHER_EXTENT_DP);
    }
}
