
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{
    ActivationPolicy, CursorKind, FocusId, FocusNode, FocusScope, HitRegion, RovingActivation,
    RovingOrientation, RovingPolicy, ScopeId, Shape, TabNavigationMode,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{FloatingMetrics, TabActiveStyle, Token, concentric_inner_radii};

use crate::primitive::{glyphs, outlined, outset_outline_radii, surface, surface_radii};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const SEGMENT_INSET: f32 = 2.0;
pub const SEGMENTED_FRAME_RADIUS: f32 = 4.0;
pub const SEGMENTED_ITEM_FALLBACK_RADIUS: f32 = 2.0;
const SEGMENT_FONT_SIZE: f32 = 13.0;

#[must_use]
fn segment_concentric_radii(desc: &SegmentedDesc, child_rect: Rect) -> [f32; 4] {
    concentric_inner_radii(
        [
            desc.rect.origin.x,
            desc.rect.origin.y,
            desc.rect.size.x,
            desc.rect.size.y,
        ],
        [desc.effective_frame_radius(); 4],
        [
            child_rect.origin.x,
            child_rect.origin.y,
            child_rect.size.x,
            child_rect.size.y,
        ],
        [desc.effective_item_fallback_radius(); 4],
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentedTokens {
    pub frame: Token,
    pub selected: Token,
    pub selected_border: Token,
    pub hover: Token,
    pub label_selected: Token,
    pub label: Token,
    pub focus_ring: Token,
}

impl SegmentedTokens {
    #[must_use]
    pub const fn from_tab_active_style(style: TabActiveStyle) -> Self {
        let active = style.tokens();
        Self {
            frame: Token::CONTROL_FILL,
            selected: active.fill_token,
            selected_border: active.border_token,
            hover: Token::HOVER,
            label_selected: active.text_token,
            label: Token::TEXT_PRIMARY,
            focus_ring: Token::FOCUS_RING,
        }
    }

    #[must_use]
    pub const fn standard() -> Self {
        Self::from_tab_active_style(TabActiveStyle::AdaptiveMonochrome)
    }

    #[must_use]
    pub const fn for_desc(desc: &SegmentedDesc) -> Self {
        Self::from_tab_active_style(desc.active_style)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SegmentedDesc {
    pub rect: Rect,
    pub labels: Vec<String>,
    pub selected: usize,
    pub thumb: Option<f32>,
    pub item_widths: Option<Vec<f32>>,
    pub disabled_mask: u64,
    pub z: u16,
    pub active_style: TabActiveStyle,
    pub floating_metrics: Option<FloatingMetrics>,
    pub style_patch: crate::style_patch::StylePatch,
}

impl SegmentedDesc {
    #[must_use]
    pub fn new(rect: Rect, labels: &[&str]) -> Self {
        Self {
            rect,
            labels: labels.iter().map(|label| (*label).to_string()).collect(),
            selected: 0,
            thumb: None,
            item_widths: None,
            disabled_mask: 0,
            z: 700,
            active_style: TabActiveStyle::AdaptiveMonochrome,
            floating_metrics: None,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_active_style(mut self, active_style: TabActiveStyle) -> Self {
        self.active_style = active_style;
        self
    }

    #[must_use]
    pub const fn with_floating_metrics(mut self, metrics: FloatingMetrics) -> Self {
        self.floating_metrics = Some(metrics);
        self
    }

    #[must_use]
    fn effective_inset(&self) -> f32 {
        self.floating_metrics
            .map_or(SEGMENT_INSET, |metrics| metrics.seg_pad)
    }

    #[must_use]
    fn effective_frame_radius(&self) -> f32 {
        self.floating_metrics
            .map_or(SEGMENTED_FRAME_RADIUS, |metrics| {
                metrics.seg_container_radius
            })
    }

    #[must_use]
    fn effective_item_fallback_radius(&self) -> f32 {
        self.floating_metrics
            .map_or(SEGMENTED_ITEM_FALLBACK_RADIUS, |metrics| {
                metrics.seg_item_radius
            })
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, &["Day", "Week", "Month"]).with_selected(0)
    }

    #[must_use]
    pub fn with_selected(mut self, selected: usize) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn with_thumb(mut self, thumb: f32) -> Self {
        self.thumb = Some(thumb);
        self
    }

    #[must_use]
    pub fn with_item_widths(mut self, widths: Vec<f32>) -> Self {
        self.item_widths = Some(widths);
        self
    }

    #[must_use]
    pub fn with_disabled_mask(mut self, mask: u64) -> Self {
        self.disabled_mask = mask;
        self
    }

    #[must_use]
    pub fn with_disabled(mut self, index: usize, disabled: bool) -> Self {
        if index < u64::BITS as usize {
            let bit = 1u64 << index;
            if disabled {
                self.disabled_mask |= bit;
            } else {
                self.disabled_mask &= !bit;
            }
        }
        self
    }

    #[must_use]
    pub fn is_disabled(&self, index: usize) -> bool {
        index < u64::BITS as usize && (self.disabled_mask >> index) & 1 == 1
    }

    fn slot_geometry(&self, index: usize) -> (f32, f32) {
        if let Some(widths) = &self.item_widths {
            if let Some(width) = widths.get(index) {
                let offset: f32 = widths[..index].iter().sum();
                return (self.rect.origin.x + offset, *width);
            }
        }
        let count = self.count();
        let width = self.rect.size.x / count as f32;
        (self.rect.origin.x + index as f32 * width, width)
    }

    #[must_use]
    pub fn thumb_rect(&self) -> Rect {
        let count = self.count();
        let inset = self.effective_inset();
        let position = self
            .thumb
            .unwrap_or(self.selected as f32)
            .clamp(0.0, (count - 1) as f32);
        let lower = position.floor() as usize;
        let frac = position - lower as f32;
        let (x0, w0) = self.slot_geometry(lower);
        let (x1, w1) = self.slot_geometry((lower + 1).min(count - 1));
        Rect::new(
            x0 + (x1 - x0) * frac + inset,
            self.rect.origin.y + inset,
            (w0 + (w1 - w0) * frac - inset * 2.0).max(8.0),
            (self.rect.size.y - inset * 2.0).max(8.0),
        )
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.labels.len().max(1)
    }

    #[must_use]
    pub fn cell_rect(&self, index: usize) -> Rect {
        let (x, width) = self.slot_geometry(index);
        Rect::new(x, self.rect.origin.y, width, self.rect.size.y)
    }

    #[must_use]
    pub fn segment_rect(&self, index: usize) -> Rect {
        let cell = self.cell_rect(index);
        let inset = self.effective_inset();
        Rect::new(
            cell.origin.x + inset,
            cell.origin.y + inset,
            (cell.size.x - inset * 2.0).max(8.0),
            (cell.size.y - inset * 2.0).max(8.0),
        )
    }

    #[must_use]
    pub fn slot_index_at(&self, pos: Vec2) -> Option<usize> {
        if !self.rect.contains_point(pos) {
            return None;
        }
        (0..self.count()).find(|&idx| self.cell_rect(idx).contains_point(pos))
    }
}

#[must_use]
pub const fn segmented_slot_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x400 + index as u64)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SegmentedState {
    pub selected: usize,
    pub hovered_slot: Option<usize>,
    pub pressed_slot: Option<usize>,
}

impl SegmentedState {
    #[must_use]
    pub const fn new(selected: usize) -> Self {
        Self {
            selected,
            hovered_slot: None,
            pressed_slot: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentedKey {
    ArrowLeft,
    ArrowRight,
}

#[must_use]
pub fn reduce_segmented_key(desc: &SegmentedDesc, current: usize, key: SegmentedKey) -> usize {
    let count = desc.count();
    let step: isize = match key {
        SegmentedKey::ArrowLeft => -1,
        SegmentedKey::ArrowRight => 1,
    };
    let mut index = current.min(count - 1) as isize;
    for _ in 0..count {
        index = (index + step).rem_euclid(count as isize);
        if !desc.is_disabled(index as usize) {
            return index as usize;
        }
    }
    current
}

#[must_use]
pub fn emit_segmented_frame(desc: &SegmentedDesc, tokens: SegmentedTokens) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3);
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();
    let frame_radius = desc.effective_frame_radius();
    let item_fallback_radius = desc.effective_item_fallback_radius();
    primitives.push(surface(desc.rect, frame_radius, tokens.frame, desc.z));
    let mut outset_outlines = Vec::new();
    if desc.thumb.is_some() {
        let thumb_rect = desc.thumb_rect();
        let thumb_radii = segment_concentric_radii(desc, thumb_rect);
        let thumb_idx = primitives.len();
        primitives.push(surface_radii(
            thumb_rect,
            thumb_radii,
            tokens.selected,
            desc.z,
        ));
        concentric_prim_fallbacks.push((thumb_idx, [item_fallback_radius; 4]));
        let outline_opacity = if tokens.selected_border == Token::NONE {
            0.0
        } else {
            1.0
        };
        let outline_idx = primitives.len();
        primitives.push(outset_outline_radii(
            thumb_rect,
            thumb_radii,
            tokens.selected_border,
            1.0,
            0.0,
            outline_opacity,
            desc.z,
        ));
        outset_outlines.push(
            crate::OutsetOutlineSpec::with_radii(
                outline_idx,
                thumb_rect,
                thumb_radii,
                crate::OutlineWidthRole::Scaled(0.5),
            )
            .with_inner_prim_index(thumb_idx),
        );
    }
    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit: None,
        a11y: None,
        focusable: false,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [frame_radius; 4])),
        ..Default::default()
    }
}

#[must_use]
pub fn emit_segmented_segment(
    node: u64,
    desc: &SegmentedDesc,
    index: usize,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SegmentedTokens,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();
    let z = desc.z;
    let frame_radius = desc.effective_frame_radius();
    let item_fallback_radius = desc.effective_item_fallback_radius();
    let segment = desc.segment_rect(index);
    let seg_radii = segment_concentric_radii(desc, segment);
    let active = index == desc.selected;
    let disabled = state.disabled || desc.is_disabled(index);
    let selected_border_opacity = if tokens.selected_border == Token::NONE {
        0.0
    } else {
        1.0
    };

    let (fill, outline_token, outline_opacity) = if desc.thumb.is_some() {
        if state.phase == PointerPhase::Hovered && !active && !disabled {
            (tokens.hover, Token::NONE, 0.0)
        } else {
            (Token::NONE, Token::NONE, 0.0)
        }
    } else if active {
        if disabled {
            (
                Token::CONTROL_DISABLED_BG,
                Token::CONTROL_DISABLED_BORDER,
                1.0,
            )
        } else {
            (
                tokens.selected,
                tokens.selected_border,
                selected_border_opacity,
            )
        }
    } else if disabled {
        (Token::CONTROL_DISABLED_BG, Token::NONE, 0.0)
    } else if state.phase == PointerPhase::Hovered {
        (tokens.hover, Token::NONE, 0.0)
    } else {
        (Token::NONE, Token::NONE, 0.0)
    };
    let slot_idx = primitives.len();
    primitives.push(surface_radii(segment, seg_radii, fill, z));
    concentric_prim_fallbacks.push((slot_idx, [item_fallback_radius; 4]));
    let outline_idx = primitives.len();
    primitives.push(outset_outline_radii(
        segment,
        seg_radii,
        outline_token,
        1.0,
        0.0,
        outline_opacity,
        z,
    ));
    let outset_outlines = vec![
        crate::OutsetOutlineSpec::with_radii(
            outline_idx,
            segment,
            seg_radii,
            crate::OutlineWidthRole::Scaled(0.5),
        )
        .with_inner_prim_index(slot_idx),
    ];

    let label_color = if disabled {
        Token::TEXT_DISABLED
    } else if active {
        tokens.label_selected
    } else {
        tokens.label
    };
    glyphs(label, label_color, z, &mut primitives, &mut payloads);

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(segment, item_fallback_radius));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), segment)
            .with_shape(Shape::Rounded {
                radii: seg_radii,
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let label_text = desc
        .labels
        .get(index)
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("Option {}", index + 1));
    let mut a11y = A11yNode::new(Role::Tab, label_text, segment)
        .clickable()
        .disabled(disabled)
        .with_position_in_set(index + 1, desc.count().max(1));
    a11y.selected = active;

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [frame_radius; 4])),
        ..Default::default()
    }
}

#[must_use]
pub fn emit_segmented(node: u64, desc: &SegmentedDesc, state: ControlState) -> WidgetOutput {
    emit_segmented_with_defaults(node, desc, state, None)
}

#[must_use]
pub fn emit_segmented_with_defaults(
    node: u64,
    desc: &SegmentedDesc,
    state: ControlState,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    emit_segmented_with_shaper_and_defaults(node, desc, state, |_, _, _| Vec::new(), style_defaults)
}

#[must_use]
pub fn emit_segmented_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SegmentedDesc,
    state: ControlState,
    shape: F,
) -> WidgetOutput {
    emit_segmented_with_shaper_and_defaults(node, desc, state, shape, None)
}

#[must_use]
pub fn emit_segmented_with_shaper_and_defaults<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SegmentedDesc,
    state: ControlState,
    mut shape: F,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Segmented,
    );
    let base_z = desc.z;
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let base_tokens = SegmentedTokens::for_desc(desc);
    let tokens = SegmentedTokens {
        frame: patch.bg.unwrap_or(base_tokens.frame),
        selected: patch
            .bg_checked
            .or(patch.accent)
            .unwrap_or(base_tokens.selected),
        selected_border: patch.border_selected.unwrap_or(base_tokens.selected_border),
        hover: patch.bg_hover.unwrap_or(base_tokens.hover),
        label_selected: patch.fg.unwrap_or(base_tokens.label_selected),
        label: patch.fg.unwrap_or(base_tokens.label),
        focus_ring: patch.focus_ring.unwrap_or(base_tokens.focus_ring),
    };
    let selected_border_opacity = if tokens.selected_border == Token::NONE {
        0.0
    } else {
        1.0
    };

    let frame_bg = if disabled {
        patch.bg_disabled.unwrap_or(Token::CONTROL_DISABLED_BG)
    } else {
        tokens.frame
    };
    let frame_border = if disabled {
        patch
            .border_disabled
            .unwrap_or(Token::CONTROL_DISABLED_BORDER)
    } else if state.selected {
        patch
            .border_selected
            .or(patch.accent)
            .unwrap_or(Token::PRIMARY)
    } else if hovered || pressed {
        patch.border_hover.unwrap_or(Token::INPUT_BORDER_HOVER)
    } else {
        patch.border.unwrap_or(Token::CONTROL_STROKE)
    };
    let frame_radius = patch.radius.unwrap_or_else(|| desc.effective_frame_radius());
    let item_fallback_radius = desc.effective_item_fallback_radius();
    let border_width = patch.border_width.unwrap_or(1.0);

    let count = desc.count();
    let active_index = desc.selected.min(count.saturating_sub(1));
    let mut primitives = Vec::with_capacity(1 + count * 2);
    let mut payloads = Vec::new();
    let mut outset_outlines = Vec::with_capacity(count);
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();

    primitives.push(outlined(
        desc.rect,
        frame_radius,
        frame_bg,
        frame_border,
        border_width,
        0.0,
        base_z,
    ));

    let slot_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let seg_radii = segment_concentric_radii(desc, seg_rect);
        let is_active = index == active_index;
        let slot_disabled = disabled || desc.is_disabled(index);

        let (slot_fill, slot_border, outline_opacity) = if is_active {
            if slot_disabled {
                (
                    Token::CONTROL_DISABLED_BG,
                    Token::CONTROL_DISABLED_BORDER,
                    1.0,
                )
            } else {
                (
                    tokens.selected,
                    tokens.selected_border,
                    selected_border_opacity,
                )
            }
        } else if slot_disabled {
            (Token::CONTROL_DISABLED_BG, Token::NONE, 0.0)
        } else if hovered {
            (tokens.hover, Token::NONE, 0.0)
        } else {
            (Token::NONE, Token::NONE, 0.0)
        };

        let slot_idx = primitives.len();
        primitives.push(surface_radii(seg_rect, seg_radii, slot_fill, slot_z));
        concentric_prim_fallbacks.push((slot_idx, [item_fallback_radius; 4]));
        let outline_idx = primitives.len();
        primitives.push(outset_outline_radii(
            seg_rect,
            seg_radii,
            slot_border,
            1.0,
            0.0,
            outline_opacity,
            slot_z,
        ));
        outset_outlines.push(
            crate::OutsetOutlineSpec::with_radii(
                outline_idx,
                seg_rect,
                seg_radii,
                crate::OutlineWidthRole::Scaled(0.5),
            )
            .with_inner_prim_index(slot_idx),
        );

        let label_color = if slot_disabled {
            Token::ON_DISABLED
        } else if is_active {
            tokens.label_selected
        } else {
            tokens.label
        };
        if let Some(text) = desc.labels.get(index) {
            let origin = Vec2::new(
                seg_rect.origin.x,
                seg_rect.origin.y + (seg_rect.height() - SEGMENT_FONT_SIZE).max(0.0) * 0.5,
            );
            let mut quads = shape(text, origin, SEGMENT_FONT_SIZE);
            if !quads.is_empty() {
                let mut min_x = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                for q in &quads {
                    min_x = min_x.min(q.rect.origin.x);
                    max_x = max_x.max(q.rect.max().x);
                }
                let ink_w = (max_x - min_x).max(0.0);
                let pad_x = 4.0;
                let target_x = seg_rect.origin.x + ((seg_rect.width() - ink_w) * 0.5).max(pad_x);
                let dx = target_x - min_x;
                for q in &mut quads {
                    q.rect.origin.x += dx;
                }
                let max_allowed_x = seg_rect.max().x - pad_x + 0.5;
                quads.retain(|q| q.rect.max().x <= max_allowed_x);
            }
            glyphs(&quads, label_color, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, SEGMENTED_FRAME_RADIUS));

    let mut list_a11y = A11yNode::new(Role::TabList, "Segmented", desc.rect)
        .disabled(disabled)
        .with_size_of_set(count);
    if count > 0 {
        list_a11y = list_a11y.with_active_descendant(segmented_item_node(node, active_index));
    }
    let mut out = WidgetOutput {
        primitives,
        payloads,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [SEGMENTED_FRAME_RADIUS; 4])),
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [SEGMENTED_FRAME_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(list_a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let slot_disabled = disabled || desc.is_disabled(index);
        let label_text = desc
            .labels
            .get(index)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Option {}", index + 1));
        let item_a11y = A11yNode::new(Role::Tab, label_text, seg_rect)
            .clickable()
            .disabled(slot_disabled)
            .selected(index == active_index)
            .with_position_in_set(index + 1, count);
        out.sub_a11y
            .push((segmented_item_node(node, index), item_a11y));
    }
    emit_segmented_focus_scope(&mut out, node, desc, disabled);
    out
}

#[must_use]
pub const fn segmented_item_node(node: u64, index: usize) -> u64 {
    segmented_slot_node(node, index)
}

#[must_use]
pub const fn segmented_focus_scope(node: u64, enabled: bool) -> FocusScope {
    FocusScope::new(ScopeId::from_raw(node))
        .with_navigation(TabNavigationMode::Once)
        .with_roving(
            RovingPolicy::linear(RovingOrientation::Horizontal, true)
                .with_activation(RovingActivation::ManualActivate),
        )
        .with_enabled(enabled)
}

fn emit_segmented_focus_scope(
    out: &mut WidgetOutput,
    node: u64,
    desc: &SegmentedDesc,
    disabled: bool,
) {
    let scope = segmented_focus_scope(node, !disabled)
        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST);
    out.with_focus_scope(scope, |o| {
        for index in 0..desc.count() {
            let slot_disabled = disabled || desc.is_disabled(index);
            o.push_focus_node(
                FocusNode::new(FocusId::new(segmented_slot_node(node, index)))
                    .with_enabled(!slot_disabled)
                    .with_activation(ActivationPolicy::Button)
                    .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
            );
        }
    });
}

#[must_use]
pub fn shape_and_emit_segmented(
    node: u64,
    desc: &SegmentedDesc,
    state: ControlState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
) -> WidgetOutput {
    let base_z = desc.z;
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let tokens = SegmentedTokens::for_desc(desc);
    let selected_border_opacity = if tokens.selected_border == Token::NONE {
        0.0
    } else {
        1.0
    };
    let frame_radius = desc.effective_frame_radius();
    let item_fallback_radius = desc.effective_item_fallback_radius();

    let frame_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        tokens.frame
    };
    let frame_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };

    let count = desc.count();
    let active_index = desc.selected.min(count.saturating_sub(1));
    let mut primitives = Vec::with_capacity(1 + count * 2);
    let mut payloads = Vec::new();
    let mut outset_outlines = Vec::with_capacity(count);
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();

    primitives.push(outlined(
        desc.rect,
        frame_radius,
        frame_bg,
        frame_border,
        1.0,
        0.0,
        base_z,
    ));

    let slot_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let seg_radii = segment_concentric_radii(desc, seg_rect);
        let is_active = index == active_index;
        let slot_disabled = disabled || desc.is_disabled(index);

        let (slot_fill, slot_border, outline_opacity) = if is_active {
            if slot_disabled {
                (
                    Token::CONTROL_DISABLED_BG,
                    Token::CONTROL_DISABLED_BORDER,
                    1.0,
                )
            } else {
                (
                    tokens.selected,
                    tokens.selected_border,
                    selected_border_opacity,
                )
            }
        } else if slot_disabled {
            (Token::CONTROL_DISABLED_BG, Token::NONE, 0.0)
        } else if hovered {
            (tokens.hover, Token::NONE, 0.0)
        } else {
            (Token::NONE, Token::NONE, 0.0)
        };

        let slot_idx = primitives.len();
        primitives.push(surface_radii(seg_rect, seg_radii, slot_fill, slot_z));
        concentric_prim_fallbacks.push((slot_idx, [item_fallback_radius; 4]));
        let outline_idx = primitives.len();
        primitives.push(outset_outline_radii(
            seg_rect,
            seg_radii,
            slot_border,
            1.0,
            0.0,
            outline_opacity,
            slot_z,
        ));
        outset_outlines.push(
            crate::OutsetOutlineSpec::with_radii(
                outline_idx,
                seg_rect,
                seg_radii,
                crate::OutlineWidthRole::Scaled(0.5),
            )
            .with_inner_prim_index(slot_idx),
        );

        let label_color = if slot_disabled {
            Token::ON_DISABLED
        } else if is_active {
            tokens.label_selected
        } else {
            tokens.label
        };
        if let Some(text) = desc.labels.get(index) {
            let pad_x = 4.0;
            let inner = Rect::new(
                seg_rect.origin.x + pad_x,
                seg_rect.origin.y,
                (seg_rect.width() - pad_x * 2.0).max(0.0),
                seg_rect.height(),
            );
            let quads = text_ctx.shape_line_ellipsized(
                text,
                inner,
                SEGMENT_FONT_SIZE,
                400,
                crate::ergonomics::AlignX::Center,
                crate::ergonomics::AlignY::Middle,
            );
            glyphs(&quads, label_color, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, SEGMENTED_FRAME_RADIUS));

    let mut list_a11y = A11yNode::new(Role::TabList, "Segmented", desc.rect)
        .disabled(disabled)
        .with_size_of_set(count);
    if count > 0 {
        list_a11y = list_a11y.with_active_descendant(segmented_item_node(node, active_index));
    }
    let mut out = WidgetOutput {
        primitives,
        payloads,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [SEGMENTED_FRAME_RADIUS; 4])),
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [SEGMENTED_FRAME_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(list_a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let slot_disabled = disabled || desc.is_disabled(index);
        let label_text = desc
            .labels
            .get(index)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Option {}", index + 1));
        let item_a11y = A11yNode::new(Role::Tab, label_text, seg_rect)
            .clickable()
            .disabled(slot_disabled)
            .selected(index == active_index)
            .with_position_in_set(index + 1, count);
        out.sub_a11y
            .push((segmented_item_node(node, index), item_a11y));
    }
    emit_segmented_focus_scope(&mut out, node, desc, disabled);
    out
}

#[must_use]
pub fn shape_and_emit_segmented_with_state(
    node: u64,
    desc: &SegmentedDesc,
    control: ControlState,
    widget_state: &SegmentedState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
) -> WidgetOutput {
    let base_z = desc.z;
    let disabled = control.disabled;
    let tokens = SegmentedTokens::for_desc(desc);
    let selected_border_opacity = if tokens.selected_border == Token::NONE {
        0.0
    } else {
        1.0
    };
    let frame_radius = desc.effective_frame_radius();
    let item_fallback_radius = desc.effective_item_fallback_radius();

    let count = desc.count();
    let active_index = widget_state.selected.min(count.saturating_sub(1));
    let any_slot_hovered = !disabled
        && widget_state
            .hovered_slot
            .is_some_and(|idx| idx < count && !desc.is_disabled(idx));
    let any_slot_pressed = !disabled
        && widget_state
            .pressed_slot
            .is_some_and(|idx| idx < count && !desc.is_disabled(idx));

    let frame_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        tokens.frame
    };
    let frame_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if control.selected {
        Token::PRIMARY
    } else if any_slot_hovered || any_slot_pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };

    let mut primitives = Vec::with_capacity(1 + count * 2);
    let mut payloads = Vec::new();
    let mut outset_outlines = Vec::with_capacity(count);
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();

    primitives.push(outlined(
        desc.rect,
        frame_radius,
        frame_bg,
        frame_border,
        1.0,
        0.0,
        base_z,
    ));

    let slot_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let seg_radii = segment_concentric_radii(desc, seg_rect);
        let is_active = index == active_index;
        let slot_disabled = disabled || desc.is_disabled(index);
        let slot_hovered = !slot_disabled && widget_state.hovered_slot == Some(index);
        let slot_pressed = !slot_disabled && widget_state.pressed_slot == Some(index);

        let (slot_fill, slot_border, outline_opacity) = if slot_disabled {
            if is_active {
                (
                    Token::CONTROL_DISABLED_BG,
                    Token::CONTROL_DISABLED_BORDER,
                    1.0,
                )
            } else {
                (Token::CONTROL_DISABLED_BG, Token::NONE, 0.0)
            }
        } else if is_active {
            (
                tokens.selected,
                tokens.selected_border,
                selected_border_opacity,
            )
        } else if slot_pressed {
            (Token::PRESSED, Token::NONE, 0.0)
        } else if slot_hovered {
            (tokens.hover, Token::NONE, 0.0)
        } else {
            (Token::NONE, Token::NONE, 0.0)
        };

        let slot_idx = primitives.len();
        primitives.push(surface_radii(seg_rect, seg_radii, slot_fill, slot_z));
        concentric_prim_fallbacks.push((slot_idx, [item_fallback_radius; 4]));
        let outline_idx = primitives.len();
        primitives.push(outset_outline_radii(
            seg_rect,
            seg_radii,
            slot_border,
            1.0,
            0.0,
            outline_opacity,
            slot_z,
        ));
        outset_outlines.push(
            crate::OutsetOutlineSpec::with_radii(
                outline_idx,
                seg_rect,
                seg_radii,
                crate::OutlineWidthRole::Scaled(0.5),
            )
            .with_inner_prim_index(slot_idx),
        );

        let label_color = if slot_disabled {
            Token::ON_DISABLED
        } else if is_active {
            tokens.label_selected
        } else {
            tokens.label
        };
        if let Some(text) = desc.labels.get(index) {
            let pad_x = 4.0;
            let inner = Rect::new(
                seg_rect.origin.x + pad_x,
                seg_rect.origin.y,
                (seg_rect.width() - pad_x * 2.0).max(0.0),
                seg_rect.height(),
            );
            let quads = text_ctx.shape_line_ellipsized(
                text,
                inner,
                SEGMENT_FONT_SIZE,
                500,
                crate::ergonomics::AlignX::Center,
                crate::ergonomics::AlignY::Middle,
            );
            glyphs(&quads, label_color, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, SEGMENTED_FRAME_RADIUS));

    let mut list_a11y = A11yNode::new(Role::TabList, "Segmented", desc.rect)
        .disabled(disabled)
        .with_size_of_set(count);
    if count > 0 {
        list_a11y = list_a11y.with_active_descendant(segmented_slot_node(node, active_index));
    }
    let mut out = WidgetOutput {
        primitives,
        payloads,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [SEGMENTED_FRAME_RADIUS; 4])),
        hit: None,
        a11y: Some(list_a11y),
        focusable: false,
        focus_visual,
        ..Default::default()
    };

    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let seg_radii = segment_concentric_radii(desc, seg_rect);
        let is_active = index == active_index;
        let slot_disabled = disabled || desc.is_disabled(index);
        let sub_key = segmented_slot_node(node, index);
        let label_text = desc
            .labels
            .get(index)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Option {}", index + 1));
        let mut a11y = A11yNode::new(Role::Tab, label_text, seg_rect)
            .clickable()
            .disabled(slot_disabled)
            .with_position_in_set(index + 1, count);
        a11y.selected = is_active;
        if !slot_disabled {
            out.with_sub_control(
                sub_key,
                HitRegion::new(sub_key, CONTROL_LAYER, u32::from(slot_z), seg_rect)
                    .with_shape(Shape::Rounded {
                        radii: seg_radii,
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                a11y,
                false,
            );
        } else {
            out.sub_a11y.push((sub_key, a11y));
        }
    }
    emit_segmented_focus_scope(&mut out, node, desc, disabled);

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> SegmentedDesc {
        SegmentedDesc::new(
            Rect::new(0.0, 0.0, 300.0, 32.0),
            &["Light", "Dark", "System"],
        )
    }

    #[test]
    fn the_slots_split_the_frame_into_equal_columns() {
        let desc = desc();
        assert_eq!(desc.count(), 3);
        assert_eq!(desc.cell_rect(0).size.x, 100.0);
        assert_eq!(desc.cell_rect(1).origin.x, 100.0);
        assert_eq!(desc.cell_rect(2).origin.x, 200.0);
    }

    #[test]
    fn the_slot_is_inset_from_its_cell() {
        let desc = desc();
        let segment = desc.segment_rect(0);
        assert_eq!(segment.origin.x, 2.0);
        assert_eq!(segment.size.x, 96.0);
    }

    #[test]
    fn the_selected_slot_is_filled_and_bordered() {
        let tokens = SegmentedTokens::standard();
        assert_eq!(tokens.selected, Token::TAB_ACTIVE_FILL_ADAPTIVE);
        assert_eq!(tokens.selected_border, Token::NONE);
        assert_eq!(tokens.label_selected, Token::TAB_ACTIVE_TEXT_ADAPTIVE);
        let d = desc().with_selected(1);
        let output = emit_segmented_segment(1, &d, 1, ControlState::default(), &[], tokens);
        assert_eq!(output.primitives.len(), 2);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            Token::TAB_ACTIVE_FILL_ADAPTIVE.raw() as u32
        );
        assert_eq!(output.primitives[0].border_width, 0);
        let outline = output.primitives[1];
        assert_eq!(outline.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(outline.opacity(), 0.0);

        let soft_tokens =
            SegmentedTokens::from_tab_active_style(TabActiveStyle::TranslucentAccentBorder);
        assert_eq!(soft_tokens.selected, Token::TAB_ACTIVE_FILL_ACCENT_SOFT);
        assert_eq!(
            soft_tokens.selected_border,
            Token::TAB_ACTIVE_BORDER_ACCENT_SOFT
        );
        assert_eq!(soft_tokens.label_selected, Token::TEXT_PRIMARY);
        let soft_out = emit_segmented_segment(1, &d, 1, ControlState::default(), &[], soft_tokens);
        assert_eq!(
            soft_out.primitives[0].fill_token_or_uv,
            Token::TAB_ACTIVE_FILL_ACCENT_SOFT.raw() as u32
        );
        let soft_outline = soft_out.primitives[1];
        assert_eq!(
            soft_outline.border_token_or_tex,
            Token::TAB_ACTIVE_BORDER_ACCENT_SOFT.raw() as u32
        );
        assert!((soft_outline.opacity() - 1.0).abs() < 0.01);

        let solid_tokens = SegmentedTokens::from_tab_active_style(TabActiveStyle::SolidAccent);
        assert_eq!(solid_tokens.selected, Token::PRIMARY);
        assert_eq!(solid_tokens.selected_border, Token::NONE);
        assert_eq!(solid_tokens.label_selected, Token::ON_PRIMARY);
    }

    #[test]
    fn an_unselected_slot_paints_nothing_on_its_own() {
        let tokens = SegmentedTokens::standard();
        let output = emit_segmented_segment(
            1,
            &desc().with_selected(1),
            0,
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(output.primitives.len(), 2);
        assert!(
            output
                .primitives
                .iter()
                .all(|primitive| primitive.fill_token_or_uv == Token::NONE.raw() as u32),
            "an idle slot must not paint a fill"
        );
        assert_eq!(output.primitives[1].opacity(), 0.0);
    }

    #[test]
    fn a_hovered_unselected_slot_paints_the_hover_fill() {
        let tokens = SegmentedTokens::standard();
        let output = emit_segmented_segment(
            1,
            &desc().with_selected(1),
            0,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.hover.raw() as u32
        );
    }

    #[test]
    fn the_frame_carries_no_hit_region() {
        let tokens = SegmentedTokens::standard();
        let output = emit_segmented_frame(&desc(), tokens);
        assert!(output.hit.is_none());
        assert!(output.a11y.is_none());
        assert_eq!(output.primitives.len(), 1);
    }

    #[test]
    fn every_slot_is_its_own_control() {
        let tokens = SegmentedTokens::standard();
        let desc = desc();
        for index in 0..desc.count() {
            let output = emit_segmented_segment(
                10 + index as u64,
                &desc,
                index,
                ControlState::default(),
                &[],
                tokens,
            );
            let hit = output.hit.expect("every segment must be clickable");
            assert_eq!(hit.node, 10 + index as u64);
            let a11y = output.a11y.expect("every segment must expose an a11y node");
            assert_eq!(a11y.role, Role::Tab);
        }
    }

    #[test]
    fn the_frame_paints_the_thumb_at_its_interpolated_position() {
        let tokens = SegmentedTokens::standard();
        let desc = desc().with_selected(2).with_thumb(1.5);
        assert!((desc.thumb_rect().origin.x - 152.0).abs() < 0.01);
        let thumb_rect = desc.thumb_rect();
        let output = emit_segmented_frame(&desc, tokens);
        assert_eq!(output.primitives.len(), 3);
        assert_eq!(
            output.primitives[1].fill_token_or_uv,
            tokens.selected.raw() as u32
        );
        assert_eq!(output.primitives[1].border_width, 0);
        let outline = output.primitives[2];
        assert_eq!(outline.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(
            outline.border_token_or_tex,
            tokens.selected_border.raw() as u32
        );
        assert!((outline.local_pos[0] - (thumb_rect.origin.x - 1.0)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (thumb_rect.origin.y - 1.0)).abs() < 1e-3);
        assert!((outline.size[0] - (thumb_rect.size.x + 2.0)).abs() < 1e-3);
        assert!((outline.size[1] - (thumb_rect.size.y + 2.0)).abs() < 1e-3);
    }

    #[test]
    fn a_thumb_frame_leaves_the_slot_fills_empty() {
        let tokens = SegmentedTokens::standard();
        let desc = desc().with_selected(1).with_thumb(1.0);
        let output = emit_segmented_segment(1, &desc, 1, ControlState::default(), &[], tokens);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            Token::NONE.raw() as u32
        );
    }

    #[test]
    fn the_thumb_is_clamped_to_the_row() {
        let desc = desc();
        assert!((desc.clone().with_thumb(-1.0).thumb_rect().origin.x - 2.0).abs() < 0.01);
        assert!((desc.clone().with_thumb(9.0).thumb_rect().origin.x - 202.0).abs() < 0.01);
    }

    #[test]
    fn default_parity_has_three_time_segments() {
        let desc = SegmentedDesc::default_parity(Rect::new(0.0, 0.0, 216.0, 34.0));
        assert_eq!(desc.labels, vec!["Day", "Week", "Month"]);
        assert_eq!(desc.selected, 0);
    }

    #[test]
    fn emit_segmented_primitive_count_is_constant_across_24_states() {
        let desc = SegmentedDesc::default_parity(Rect::new(0.0, 0.0, 216.0, 34.0));
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_segmented(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn slot_index_at_maps_equal_and_custom_widths() {
        let equal = desc();
        assert_eq!(equal.slot_index_at(Vec2::new(10.0, 16.0)), Some(0));
        assert_eq!(equal.slot_index_at(Vec2::new(150.0, 16.0)), Some(1));
        assert_eq!(equal.slot_index_at(Vec2::new(250.0, 16.0)), Some(2));
        assert_eq!(equal.slot_index_at(Vec2::new(-1.0, 16.0)), None);

        let custom = desc().with_item_widths(vec![60.0, 140.0, 100.0]);
        assert_eq!(custom.slot_index_at(Vec2::new(50.0, 16.0)), Some(0));
        assert_eq!(custom.slot_index_at(Vec2::new(70.0, 16.0)), Some(1));
        assert_eq!(custom.slot_index_at(Vec2::new(210.0, 16.0)), Some(2));
    }

    #[test]
    fn shape_and_emit_segmented_with_state_registers_sub_controls_and_skips_disabled_hits() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = crate::ergonomics::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let desc = desc().with_selected(0).with_disabled(1, true);
        let state = SegmentedState {
            selected: 0,
            hovered_slot: Some(2),
            pressed_slot: None,
        };
        let out = shape_and_emit_segmented_with_state(
            100,
            &desc,
            ControlState::default(),
            &state,
            &mut ctx,
        );
        assert!(out.hit.is_none());
        assert_eq!(out.sub_hits.len(), 2);
        assert_eq!(out.sub_hits[0].node, segmented_slot_node(100, 0));
        assert_eq!(out.sub_hits[1].node, segmented_slot_node(100, 2));
        let tokens = SegmentedTokens::standard();
        let disabled_slot_prim = out
            .primitives
            .iter()
            .find(|prim| (prim.local_pos[0] - desc.segment_rect(1).origin.x).abs() < 0.01)
            .expect("disabled slot primitive must exist");
        assert_eq!(
            disabled_slot_prim.fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_BG.raw())
        );
        let hovered_slot_prim = out
            .primitives
            .iter()
            .find(|prim| (prim.local_pos[0] - desc.segment_rect(2).origin.x).abs() < 0.01)
            .expect("hovered slot primitive must exist");
        assert_eq!(
            hovered_slot_prim.fill_token_or_uv,
            u32::from(tokens.hover.raw())
        );
    }

    #[test]
    fn selected_slot_hover_press_disabled_and_focus_follow_tab_active_style() {
        let d = desc().with_selected(1);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            let out = emit_segmented(
                1,
                &d,
                ControlState {
                    phase,
                    focused: true,
                    focus_visible: true,
                    disabled: false,
                    selected: false,
                },
            );
            assert!(out.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::TAB_ACTIVE_FILL_ADAPTIVE.raw())
            }));
            assert!(!out.primitives.iter().any(|p| {
                (p.size[1] - 2.0).abs() < 1e-3
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
            }));
            assert!(out.focus_visual.is_some());
        }

        let solid_out = emit_segmented(
            1,
            &d.clone().with_active_style(TabActiveStyle::SolidAccent),
            ControlState::default(),
        );
        assert!(solid_out.primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()) && p.size[1] > 4.0
        }));

        let soft_out = emit_segmented(
            1,
            &d.clone()
                .with_active_style(TabActiveStyle::TranslucentAccentBorder),
            ControlState::default(),
        );
        assert!(soft_out.primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::TAB_ACTIVE_FILL_ACCENT_SOFT.raw())
        }));
        assert!(soft_out.primitives.iter().any(|p| {
            p.border_token_or_tex == u32::from(Token::TAB_ACTIVE_BORDER_ACCENT_SOFT.raw())
                && p.opacity() > 0.99
        }));

        let disabled_out = emit_segmented(
            1,
            &d,
            ControlState {
                disabled: true,
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
        );
        assert!(!disabled_out.primitives.iter().any(|p| {
            (p.size[1] - 2.0).abs() < 1e-3 && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
        }));
        assert!(disabled_out.focus_visual.is_none());
    }

    #[test]
    fn segmented_concentric_inner_radii_match_slot_position_across_scales() {
        use unbound_theme::{CornerContext, CornerPreset, CornerRadiusScale, CornerSettings};

        let multi = desc().with_selected(0);
        let single = SegmentedDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), &["Only"]);

        let cases = [
            (CornerPreset::Sharp, CornerRadiusScale::Standard, 0.0, 0.0),
            (CornerPreset::CssRound, CornerRadiusScale::None, 0.0, 0.0),
            (CornerPreset::CssRound, CornerRadiusScale::Compact, 1.0, 1.5),
            (
                CornerPreset::CssRound,
                CornerRadiusScale::Standard,
                2.0,
                2.0,
            ),
            (
                CornerPreset::XiaomiAlive,
                CornerRadiusScale::Generous,
                4.0,
                3.0,
            ),
            (
                CornerPreset::IosSquircle,
                CornerRadiusScale::Generous,
                4.0,
                3.0,
            ),
        ];

        for (preset, scale, exp_outer, exp_fb) in cases {
            let corner_ctx = CornerContext::new(CornerSettings {
                preset,
                radius_scale: scale,
                custom_n: 3.0,
            });
            let mut collector = crate::SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            collector.push(
                0x5E11,
                emit_segmented(0x5E11, &multi, ControlState::default()),
            );

            let seg0_x = multi.segment_rect(0).origin.x;
            let seg1_x = multi.segment_rect(1).origin.x;
            let seg2_x = multi.segment_rect(2).origin.x;
            let seg_h = multi.segment_rect(0).size.y;
            let find_slot = |x: f32| {
                collector
                    .primitives
                    .iter()
                    .find(|p| (p.local_pos[0] - x).abs() < 0.01 && (p.size[1] - seg_h).abs() < 0.01)
                    .expect("segment slot primitive must exist")
            };

            let first = find_slot(seg0_x);
            let middle = find_slot(seg1_x);
            let last = find_slot(seg2_x);
            assert_eq!(
                unbound_math::f16::unpack_radii(first.corner_radii),
                [exp_outer, exp_fb, exp_fb, exp_outer],
                "first slot mismatch for {preset:?}/{scale:?}"
            );
            assert_eq!(
                unbound_math::f16::unpack_radii(middle.corner_radii),
                [exp_fb; 4],
                "middle slot mismatch for {preset:?}/{scale:?}"
            );
            assert_eq!(
                unbound_math::f16::unpack_radii(last.corner_radii),
                [exp_fb, exp_outer, exp_outer, exp_fb],
                "last slot mismatch for {preset:?}/{scale:?}"
            );
            for slot in [first, middle, last] {
                assert!(!slot.is_corner_exempt());
                assert!((slot.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
            }

            let mut single_collector = crate::SceneCollector::default();
            single_collector.set_corner_context(corner_ctx);
            single_collector.push(
                0x5E12,
                emit_segmented(0x5E12, &single, ControlState::default()),
            );
            let only_rect = single.segment_rect(0);
            let only = single_collector
                .primitives
                .iter()
                .find(|p| {
                    (p.local_pos[0] - only_rect.origin.x).abs() < 0.01
                        && (p.size[1] - only_rect.size.y).abs() < 0.01
                })
                .expect("single segment slot primitive must exist");
            assert_eq!(
                unbound_math::f16::unpack_radii(only.corner_radii),
                [exp_outer; 4],
                "single slot mismatch for {preset:?}/{scale:?}"
            );
            assert!(!only.is_corner_exempt());
            assert!((only.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
        }
    }
}
